//! Running a search: one optimizer run from a start stone, and the whole search with its second
//! starts (for the look, without the look gate, at the whole change of the critical angle).

use super::{
    Removed, SearchCandidate, SearchError, SearchInputs, SearchReport, StartPoint,
    bounds::prepared_search,
    candidates::{
        Columns, Ranked, Ranking, RatedStone, RunContext, delivered_numbers, ranked_candidates,
    },
    start::{Start, choose_start, look_keeping_start, whole_start},
};
use crate::retarget::{
    look::{LOOK_GUARD, look_baseline},
    validity::{AnalysisStop, InvalidReason, StoneAnalysis},
};
use pleochroma_cut_core::{
    LookBaseline, OptimizeOptions, OptimizeResult, SearchHooks,
    meet_preservation::{MeetPreservationBaseline, PreservationViolation},
    optimize::SearchStage,
    optimize_design_with,
};
use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// The live design as a stone, solved with `cancel` wired into the solver.
///
/// When the search was handed a check that was made for the same design, plan and girdle
/// allowance ([`SearchInputs::checked`]) and its analysis of the original stone is `Ok`, that
/// analysis is used as it is instead of analysing the design again.
///
/// Analysis distinguishes a cancelled solve or baseline capture from an unusable design.
fn analyze_original(
    inputs: &SearchInputs<'_>,
    cancel: &AtomicBool,
    should_stop: &dyn Fn() -> bool,
) -> Result<StoneAnalysis, SearchError> {
    if let Some(checked) = inputs
        .checked
        .filter(|checked| checked.matches(inputs.design, inputs.plan, inputs.settings.girdle))
        && let Ok(original) = checked.original().as_ref()
    {
        if should_stop() {
            return Err(SearchError::Cancelled);
        }
        return Ok(original.clone());
    }
    let original = crate::retarget::validity::analyze_controlled(
        inputs.design,
        true,
        &pleochroma::geometry::meet_solver::SolveControl::with_cancel(cancel),
    )
    .map_err(|stop| match stop {
        AnalysisStop::Cancelled => SearchError::Cancelled,
        AnalysisStop::Invalid(reason) => SearchError::Unusable(reason),
    })?;
    if should_stop() {
        return Err(SearchError::Cancelled);
    }
    Ok(original)
}

/// What a search computes once from its inputs: the columns and the design score of `live`.
fn ranking_of(inputs: &SearchInputs<'_>, live: &RatedStone<'_>) -> Ranking {
    Ranking {
        columns: Columns::measure(inputs, live),
        design_score: delivered_numbers(inputs, live, live).score,
    }
}

/// The original meet network a search reports: the one the analysis of the live design
/// captured. `Unusable` when it has none, an analysis with hinges always captures it.
pub(super) fn search_baseline(
    original: &StoneAnalysis,
) -> Result<&Arc<MeetPreservationBaseline>, SearchError> {
    original
        .preservation
        .as_ref()
        .ok_or(SearchError::Unusable(InvalidReason::MissingBaseline))
}

/// One run of the optimizer from the start stone, with `on_progress` hearing its counts.
fn run_optimizer(
    inputs: &SearchInputs<'_>,
    start: &RatedStone<'_>,
    options: &OptimizeOptions,
    cancel: &AtomicBool,
    on_progress: &dyn Fn(usize, SearchStage),
) -> Result<OptimizeResult, SearchError> {
    let hooks = SearchHooks {
        cancel: Some(cancel),
        on_progress: Some(on_progress),
        on_start: None,
    };
    // The optimizer takes one prepared gem per run. It explores with the start's
    // material, and the editor scores each returned stone again before ranking.
    let result = optimize_design_with(
        start.design,
        &start.target,
        &inputs.settings.config(),
        options,
        &hooks,
    );
    // A run that was cancelled may end in an error of its own; either way it was cancelled.
    if cancel.load(Ordering::Relaxed) {
        return Err(SearchError::Cancelled);
    }
    result.map_err(|error| match AnalysisStop::from(error) {
        AnalysisStop::Cancelled => SearchError::Cancelled,
        AnalysisStop::Invalid(InvalidReason::DoesNotSolve(why)) => SearchError::Solve(why),
        AnalysisStop::Invalid(InvalidReason::Preservation(
            failure @ PreservationViolation::ProjectionFailed { .. },
        )) => SearchError::Unusable(InvalidReason::ProjectionFailed(failure)),
        AnalysisStop::Invalid(reason) => SearchError::Unusable(reason),
    })
}

/// What one optimizer run found, as the report gives it.
pub(super) struct Ran {
    /// The valid options, in the report's order.
    pub(super) candidates: Vec<SearchCandidate>,
    /// The reasons of every result the gate refused.
    pub(super) dropped: Vec<Vec<InvalidReason>>,
    /// The counts of the results that were left out besides the gate's refusals.
    pub(super) removed: Removed,
    /// The evaluations the run spent.
    pub(super) evaluations: usize,
    /// How many angles the run could vary.
    pub(super) free_tiers: usize,
}

impl Ran {
    /// Whether at least one of the options keeps the design's look.
    pub(super) fn keeps_the_look(&self) -> bool {
        self.candidates
            .iter()
            .any(|candidate| candidate.validity.keeps_look() == Some(true))
    }
}

/// One optimizer run from `start` and its ranked options.
///
/// With a `look` the run only accepts stones that keep it. `also` is a start the search left
/// for `start`; its stone is offered among the options ([`ranked_candidates`]). `context`
/// holds the columns and the design score the search computed once from its inputs, and the
/// flag that cancels it.
pub(super) fn search_from(
    inputs: &SearchInputs<'_>,
    original_stone: &RatedStone<'_>,
    start: &Start,
    look: Option<&Arc<LookBaseline>>,
    also: Option<&Start>,
    context: RunContext<'_>,
    on_progress: &dyn Fn(usize, SearchStage),
) -> Result<Ran, SearchError> {
    let stone = &start.attempt;
    let start_analysis = stone
        .analysis
        .as_ref()
        .map_err(|reason| SearchError::Unusable(reason.clone()))?;
    let original = original_stone.analysis;
    let start_stone =
        RatedStone::new(&stone.design, start_analysis, inputs).map_err(SearchError::Unusable)?;
    let (mut options, free_tiers) =
        prepared_search(inputs, original, &stone.design, start_analysis);
    // "Keep the design's look": the look to hold to is the live design's, not the start
    // stone's, which the Shift has changed already.
    if let Some(look) = look {
        options.look_guard = Some(LOOK_GUARD);
        options.look_baseline = Some(Arc::clone(look));
    }
    let result = run_optimizer(inputs, &start_stone, &options, context.cancel, on_progress)?;
    let Ranked {
        candidates,
        dropped,
        removed,
    } = ranked_candidates(
        inputs,
        original_stone,
        start,
        &start_stone,
        also,
        &result.candidates,
        context,
    )?;
    Ok(Ran {
        candidates,
        dropped,
        removed,
        evaluations: result.outcome.evaluations,
        free_tiers,
    })
}

/// Whether the run from the whole change of the critical angle (`whole`) replaces the run
/// that would be reported otherwise (`first`).
///
/// It does when it has an option and `first` has none, or its best option scores lower (the
/// score is the loss: lower is better) than the best option of `first`. A tie stays with
/// `first`. Under a look gate (`gated`) it must also have an option that keeps the look.
pub(super) fn whole_replaces(first: &Ran, whole: &Ran, gated: bool) -> bool {
    let Some(best) = whole.candidates.first() else {
        return false;
    };
    if gated && !whole.keeps_the_look() {
        return false;
    }
    first
        .candidates
        .first()
        .is_none_or(|incumbent| best.numbers.score < incumbent.numbers.score)
}

/// Counts the evaluations of every optimizer run of one search, so `on_progress` hears a single
/// count over all runs, which never falls back.
pub(super) struct RunCounter<'a> {
    done: Cell<usize>,
    on_progress: &'a dyn Fn(usize, SearchStage),
}

impl<'a> RunCounter<'a> {
    pub(super) const fn new(on_progress: &'a dyn Fn(usize, SearchStage)) -> Self {
        Self {
            done: Cell::new(0),
            on_progress,
        }
    }

    /// Reports `count` evaluations of the current run, after those of every earlier run.
    fn report(&self, count: usize, stage: SearchStage) {
        (self.on_progress)(self.done.get() + count, stage);
    }

    /// Adds the evaluations a finished run spent, so the next run continues from there.
    fn finish(&self, evaluations: usize) {
        self.done.set(self.done.get() + evaluations);
    }
}

/// What the runs from the first start (and from the second start for the look, or without the
/// look gate) found.
pub(super) struct FirstStage {
    /// The run whose options the search reports so far.
    pub(super) ran: Ran,
    /// The start the search left the first one for, when it left it for the look.
    pub(super) look_start: Option<Start>,
    /// Whether `ran` is the run from `look_start`.
    pub(super) look_started: bool,
    /// Whether `ran` is the run without the look gate.
    pub(super) look_fallback: bool,
    /// The evaluations of every run so far.
    pub(super) evaluations: usize,
}

/// The run from `start` and, when it found no stone that keeps the look, the run from the
/// largest part of the Shift change that keeps it, or else, when `start` had left the look, the
/// run without the look gate. `run` makes one optimizer run ([`search_from`] in production), and
/// `counter` hears the evaluations of all of them as one count.
pub(super) fn first_stage<F>(
    inputs: &SearchInputs<'_>,
    original: &RatedStone<'_>,
    start: &Start,
    look: Option<&Arc<LookBaseline>>,
    cancel: &AtomicBool,
    counter: &RunCounter<'_>,
    run: &mut F,
) -> Result<FirstStage, SearchError>
where
    F: FnMut(&Start, Option<&Arc<LookBaseline>>, Option<&Start>) -> Result<Ran, SearchError>,
{
    let should_stop = || cancel.load(Ordering::Relaxed);
    let first = run(start, look, None)?;
    counter.finish(first.evaluations);
    let mut evaluations = first.evaluations;
    let found_none = look.is_some() && !first.keeps_the_look();
    // The search found no stone that keeps the look. When its start had left the look already,
    // that says little: it tries again from the largest part of the Shift change that keeps it.
    let look_start = match look {
        Some(look) if found_none => {
            look_keeping_start(inputs, original.analysis, look, start, &should_stop)?
        }
        _ => None,
    };
    let second = match &look_start {
        Some(part) => {
            let ran = run(part, look, Some(start))?;
            counter.finish(ran.evaluations);
            evaluations += ran.evaluations;
            ran.keeps_the_look().then_some(ran)
        }
        None => None,
    };
    // Without a facet to vary, a run without the gate would find what the first run did. A start
    // that keeps the look is already a stone that keeps it, so no run without the gate is made
    // for it either.
    let look_fallback = found_none
        && second.is_none()
        && first.free_tiers > 0
        && look.is_some_and(|look| start.keeps_look(look) != Some(true));
    let look_started = second.is_some();
    let ran = match second {
        Some(ran) => ran,
        None if look_fallback => {
            let ran = run(start, None, None)?;
            counter.finish(ran.evaluations);
            evaluations += ran.evaluations;
            ran
        }
        None => first,
    };
    Ok(FirstStage {
        ran,
        look_start,
        look_started,
        look_fallback,
        evaluations,
    })
}

/// The run from the whole change of the critical angle, when that is a valid second start
/// ([`whole_start`]): it is requested through `run_from` with the look `gate` and the start
/// `started`, and it replaces `ran` when [`whole_replaces`] says so.
///
/// Returns the reported run, whether the whole run replaced it and the evaluations the whole
/// run spent (`0` when there was no whole start). `run_from` makes one optimizer run
/// ([`search_from`] in production).
pub(super) fn whole_stage<F>(
    inputs: &SearchInputs<'_>,
    original: &StoneAnalysis,
    cancel: &AtomicBool,
    gate: Option<&Arc<LookBaseline>>,
    started: &Start,
    ran: Ran,
    run_from: &mut F,
) -> Result<(Ran, bool, usize), SearchError>
where
    F: FnMut(&Start, Option<&Arc<LookBaseline>>, Option<&Start>) -> Result<Ran, SearchError>,
{
    let should_stop = || cancel.load(Ordering::Relaxed);
    let Some(whole) = whole_start(inputs, original, &should_stop)? else {
        return Ok((ran, false, 0));
    };
    let second = run_from(&whole, gate, Some(started))?;
    let evaluations = second.evaluations;
    let replaced = whole_replaces(&ran, &second, gate.is_some());
    Ok((if replaced { second } else { ran }, replaced, evaluations))
}

/// Runs the whole search.
///
/// With "Keep the design's look" ([`SearchSettings::keep_look`](super::SearchSettings::keep_look))
/// the optimizer only accepts stones that keep the look of the live design. When it finds none,
/// and the stone it started from (the Shift result, or its largest valid part) had left the
/// look already, it tries again from the largest part of the Shift change that keeps the look
/// ([`SearchReport::look_start`]) and offers the stone it left among the options. When no valid
/// option keeps the look after that, and the start had left the look, the optimizer runs
/// without that gate, from the first start: a stone that changes the look, and says so, is
/// better than none ([`SearchReport::look_fallback`]). A start that keeps the look is already a
/// stone that keeps it, so no such run is made for it.
///
/// A Shift that moves the pavilion only part of the way starts the search at the edge of what
/// it may try, and a descent keeps to the basin of its start. So the search also runs from the
/// whole change of the critical angle (`start::whole_start`), with the look gate the reported
/// run used, and reports that run when its best option scores better than the best option of
/// the first (a tie stays with the first; under the gate it must keep the look)
/// ([`SearchReport::whole_start`]).
///
/// Each optimizer run uses one gem prepared for its starting geometry. Full scoring
/// for the report uses each delivered stone's own geometry and material scale. As with
/// the Fast columns, this reporting work is outside the optimizer's evaluation budget.
///
/// `on_progress` hears one count over all runs, which never falls back; the most it can reach
/// is the `most_steps` of [`SearchSettings::search_budget`](super::SearchSettings::search_budget).
/// [`SearchReport::evaluations`] is the sum over every run. A search runs once when its first
/// run finds a stone that keeps the look (or the look is off) and the Shift is the whole
/// change, and at most `search_budget(..).runs` times.
///
/// `cancel` is read during solves and validations and between steps. A refusal from the
/// original solve before it reaches its first cancel point keeps its own cause.
/// `on_progress` hears the running evaluation count and the stage on the calling thread.
/// The optimizer may use threads of its
/// own (a short-lived pair per tier decision, and one lane per start in a multi-start run),
/// and a projected proposal is several authoring solves, so this call is meant for a worker
/// thread.
///
/// A search handed a [`CheckedShift`](crate::retarget::check::CheckedShift) that was made for
/// the same design, plan and girdle allowance ([`SearchInputs::checked`]) starts from that
/// check's analysis of the live design and Shift stone instead of analysing the design and
/// checking the Shift again. The two optical columns of the live design and its score in
/// the target material are computed once for the whole search, whatever its runs.
///
/// # Errors
///
/// [`SearchError::Unusable`] when the live design cannot be compared with (it does not solve
/// or close, or its meet network cannot be captured), a start stone cannot be measured,
/// or the optimizer refuses the geometry;
/// [`SearchError::Solve`] when the optimizer failed (its message); [`SearchError::Cancelled`]
/// when a solve or search step stopped for `cancel`.
pub fn run_search(
    inputs: &SearchInputs<'_>,
    cancel: &AtomicBool,
    on_progress: &dyn Fn(usize, SearchStage),
) -> Result<SearchReport, SearchError> {
    let should_stop = || cancel.load(Ordering::Relaxed);
    let original = analyze_original(inputs, cancel, &should_stop)?;
    let live = RatedStone::new(inputs.design, &original, inputs).map_err(SearchError::Unusable)?;
    let ranking = ranking_of(inputs, &live);
    if should_stop() {
        return Err(SearchError::Cancelled);
    }

    let (start, shift_validity) = choose_start(inputs, &original, &should_stop)?;
    let look = inputs
        .settings
        .keep_look
        .then(|| look_baseline(&original))
        .flatten()
        .map(Arc::new);
    let context = RunContext {
        ranking: &ranking,
        cancel,
    };
    let counter = RunCounter::new(on_progress);
    let mut run = |start: &Start,
                   look: Option<&Arc<LookBaseline>>,
                   also: Option<&Start>|
     -> Result<Ran, SearchError> {
        search_from(
            inputs,
            &live,
            start,
            look,
            also,
            context,
            &|count, stage| counter.report(count, stage),
        )
    };
    let stage = first_stage(
        inputs,
        &live,
        &start,
        look.as_ref(),
        cancel,
        &counter,
        &mut run,
    )?;
    let FirstStage {
        ran,
        look_start,
        look_started,
        look_fallback,
        mut evaluations,
    } = stage;
    let started = if look_started {
        look_start.as_ref().unwrap_or(&start)
    } else {
        &start
    };
    // The look gate the reported run used: none after a look fallback.
    let gate = if look_fallback { None } else { look.as_ref() };
    let (ran, whole_used, whole_evaluations) =
        whole_stage(inputs, &original, cancel, gate, started, ran, &mut run)?;
    counter.finish(whole_evaluations);
    evaluations += whole_evaluations;
    let point = if whole_used {
        StartPoint::Whole
    } else {
        started.point
    };
    if cancel.load(Ordering::Relaxed) {
        return Err(SearchError::Cancelled);
    }
    let baseline = search_baseline(&original)?;

    Ok(SearchReport {
        start: point,
        look_start: look_started && !whole_used,
        shift_validity,
        candidates: ran.candidates,
        dropped: ran.dropped,
        removed: ran.removed,
        evaluations,
        free_tiers: ran.free_tiers,
        keep_look: inputs.settings.keep_look,
        look_fallback,
        baseline: Arc::clone(baseline),
    })
}
