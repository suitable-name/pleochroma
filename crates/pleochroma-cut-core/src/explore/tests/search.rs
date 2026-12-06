//! Tests of the run of one step: determinism, diversity, the rating range, cancel, the tried
//! summary, the one-place rule of the final scoring and "Explore Further".
//!
//! The runs are Quick sized on the standard round brilliant, restricted to the two angle families
//! that every run includes, with two seeds each and no refinement. A run is traced once and shared
//! through [`quick`], so most tests read a finished result. A second tiny run adds probes and the
//! `Blocks` scope ([`probing`]); with `steps = 1` and every later-step number set it is still the
//! run of one step. No test pins a traced number. The multi-step run is tested in `deep.rs`.

use super::{brilliant, brilliant_base, diamond};
use crate::explore::{
    EXPLORE_MODEL_VERSION,
    gate::check_with,
    score::{FinalScorer, LocalScorer, ScoreFailure},
    search::{
        ExploreRun, candidate_seed, explore_design_run, explore_design_with, explore_further_run,
        explore_further_with, extend_chain, run_cache_key, run_cache_key_on,
    },
    sense::MeasuredFigures,
    types::{
        ExploreConfig, ExploreHooks, ExploreOptions, ExploreProgress, ExploreResult, ExploreStage,
        GateRules, GatedStone, MoveFamily, MoveParams, NotTried, Path, PathId, PathStep,
        RefineScope, ScoredOn,
    },
};
use pleochroma::{color::metrics::tilt_window_means, optics::materials::GemMaterial};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

/// The Quick request of the tests: two seeds a family, no refinement, `lanes` lanes.
fn quick_config(lanes: usize) -> ExploreConfig {
    let mut config = ExploreConfig::quick(7);
    config.budget.seeds_per_family = 2;
    config.budget.keep_per_family = 1;
    config.max_lanes = Some(lanes);
    config
}

/// Only the two angle families: M6 and M5 are controls, so they run whatever fired.
fn quick_options() -> ExploreOptions {
    ExploreOptions {
        families: Some(BTreeSet::from([MoveFamily::Pavilion, MoveFamily::Crown])),
        ..ExploreOptions::default()
    }
}

/// No family at all: a run that senses the base and stops.
fn sensing_only() -> ExploreOptions {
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
        &quick_config(lanes),
        &quick_options(),
        &[],
        &ExploreHooks::none(),
    )
}

/// The shared Quick run on one lane.
fn quick() -> &'static ExploreResult {
    static RESULT: OnceLock<ExploreResult> = OnceLock::new();
    RESULT.get_or_init(|| run_quick(1))
}

/// The tried summary of `result` adds up: every seed of a tried family is a gate failure, too
/// sensitive, the same as an earlier stone, shown or worse, and what is shown is what the paths
/// hold.
pub(super) fn assert_adds_up(result: &ExploreResult) {
    assert_eq!(result.tried.families.len(), MoveFamily::ALL.len());
    for (entry, family) in result.tried.families.iter().zip(MoveFamily::ALL) {
        assert_eq!(entry.family, family);
        if entry.not_tried.is_some() {
            assert_eq!(entry.seeds, 0, "{family:?} was not tried");
            continue;
        }
        assert_eq!(
            entry.seeds,
            entry.gate_failure_count()
                + entry.too_sensitive
                + entry.same_as_earlier
                + entry.worse
                + entry.shown,
            "{family:?}"
        );
        let held = result
            .paths
            .iter()
            .filter(|path| path.family == family)
            .count();
        assert_eq!(entry.shown, held, "{family:?}");
    }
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

    let narrow_key = run_cache_key(&brilliant(), &diamond(), &quick_config(1), &quick_options());
    let wide_key = run_cache_key(&brilliant(), &diamond(), &config, &quick_options());
    assert_ne!(narrow_key, wide_key, "the two ranges are two results");
}

#[test]
fn the_cache_key_follows_what_changes_the_result() {
    let design = brilliant();
    let material = diamond();
    let config = quick_config(1);
    let options = quick_options();
    let key = run_cache_key(&design, &material, &config, &options);
    assert_eq!(key, run_cache_key(&design, &material, &config, &options));
    let lanes = quick_config(4);
    assert_eq!(
        key,
        run_cache_key(&design, &material, &lanes, &options),
        "the lane count changes no result"
    );
    let seeded = ExploreConfig { seed: 8, ..config };
    assert_ne!(key, run_cache_key(&design, &material, &seeded, &options));
    assert_ne!(
        key,
        run_cache_key(&design, &material, &config, &sensing_only())
    );
    assert_ne!(
        key,
        run_cache_key_on(
            &design,
            &material,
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
        &quick_config(1),
        &quick_options(),
        &[],
        &hooks,
    );
    assert!(result.stopped_early);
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
struct Server;

impl FinalScorer for Server {
    fn measure(
        &self,
        stone: &GatedStone,
        material: &GemMaterial,
        tilt_rating_range_deg: u16,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<MeasuredFigures, ScoreFailure> {
        LocalScorer.measure(stone, material, tilt_rating_range_deg, cancel)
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
        },
    );
    assert!(
        offline.calls.load(Ordering::Relaxed) >= 1,
        "the run reached the final stage"
    );
    assert_eq!(offline.gave_up.load(Ordering::Relaxed), 1, "given up once");
    assert_eq!(result.scored_on, ScoredOn::ThisComputer);
    assert_eq!(&result, quick(), "the local stage is the local run");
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

#[test]
fn a_scorer_that_answers_decides_where_the_run_was_scored() {
    let config = quick_config(1);
    let options = quick_options();
    let result = explore_design_run(
        &brilliant(),
        &diamond(),
        &ExploreRun {
            config: &config,
            options: &options,
            extra: &[],
            hooks: &ExploreHooks::none(),
            scorer: &Server,
        },
    );
    let mut expected = quick().clone();
    expected.scored_on = ScoredOn::Worker("server".to_string());
    assert_eq!(result, expected);
}

/// A path of an earlier run: the brilliant itself, with the figures of the run's base.
fn stored_path(earlier: &ExploreResult) -> Path {
    let gated = check_with(
        &brilliant_base(),
        &brilliant(),
        MoveFamily::Pavilion,
        GateRules::default(),
    )
    .expect("a design passes the gate against itself");
    let mut params = MoveParams::new(MoveFamily::Pavilion);
    params.ordinal = 3;
    Path {
        id: PathId(7),
        parent: None,
        family: MoveFamily::Pavilion,
        params: params.clone(),
        chain: vec![params.clone()],
        steps: vec![PathStep {
            family: MoveFamily::Pavilion,
            params,
            design: brilliant(),
            utility: 0.1,
            full_figures: true,
            figures: Some(earlier.base.figures.clone()),
        }],
        design: brilliant(),
        addresses: crate::explore::types::WeaknessKind::ViewerReflection,
        figures: earlier.base.figures.clone(),
        base_figures: earlier.base.figures.clone(),
        gated,
        utility: 0.1,
        costs: Vec::new(),
    }
}

#[test]
fn explore_further_needs_a_path_of_the_earlier_result() {
    let earlier = quick();
    let missing = explore_further_with(
        earlier,
        PathId(999),
        &diamond(),
        &quick_config(1),
        &sensing_only(),
        &[],
        &ExploreHooks::none(),
    );
    assert!(missing.is_none());
}

#[test]
fn explore_further_takes_its_weaknesses_from_the_stored_figures() {
    let mut earlier = quick().clone();
    let path = stored_path(&earlier);
    earlier.paths = vec![path.clone()];
    let result = explore_further_with(
        &earlier,
        path.id,
        &diamond(),
        &quick_config(1),
        &sensing_only(),
        &[],
        &ExploreHooks::none(),
    )
    .expect("the path is in the earlier result");
    assert_eq!(
        result.base.figures, path.figures,
        "stage 1 traces nothing the path already holds"
    );
    assert_eq!(result.weaknesses, quick().weaknesses);
    assert_eq!(result.tilt_rating_range_deg, 30);
    assert_adds_up(&result);

    // A wider range traces the missing profile entries; the rest of the figures stand.
    let wide = explore_further_with(
        &earlier,
        path.id,
        &diamond(),
        &quick_config(1).with_tilt_rating_range(90),
        &sensing_only(),
        &[],
        &ExploreHooks::none(),
    )
    .expect("the path is in the earlier result");
    assert_eq!(wide.base.figures.tilt.max_tilt_deg, 90);
    assert_eq!(wide.base.figures.tilt_rating_range_deg, 90);
    assert_eq!(wide.base.figures.pattern, path.figures.pattern);
    assert_eq!(wide.base.figures.table_up, path.figures.table_up);
}

#[test]
fn explore_further_runs_keep_the_chain_of_their_parent() {
    let mut earlier = quick().clone();
    let path = stored_path(&earlier);
    earlier.paths = vec![path.clone()];
    let config = quick_config(1);
    let options = quick_options();
    let result = explore_further_run(
        &earlier,
        path.id,
        &diamond(),
        &ExploreRun {
            config: &config,
            options: &options,
            extra: &[],
            hooks: &ExploreHooks::none(),
            scorer: &LocalScorer,
        },
    )
    .expect("the path is in the earlier result");
    assert_adds_up(&result);
    for next in &result.paths {
        assert_eq!(next.parent, Some(path.id));
        assert_eq!(next.chain.len(), path.chain.len() + 1);
        assert_eq!(next.chain[..path.chain.len()], path.chain[..]);
        assert_eq!(next.chain.last(), Some(&next.params));
    }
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
