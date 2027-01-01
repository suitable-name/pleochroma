//! The plan job itself: read the designs from the store, resolve their rules and outlines, search
//! on the caller's lanes with the caller's hooks, and assemble the layouts.

use std::collections::{BTreeMap, BTreeSet};

use pleochroma_vault::model::solid_extents::StoredSolidExtents;

use super::{DesignStore, PlanJob, append_locked, axis};
use crate::rough_plan::{
    CandidateDesign, CutOrder, CutPlan, PlanHooks, PlanInput, PlanSettings, RoughLayout,
    candidates::{candidates_from, no_candidates_message, prepare_design_hulls_ruled},
    orientation::OrientationAlternative,
    pipeline::rules_by_design,
    plan_with,
};

/// The most stones a saved layout holds (48 slabs of 48 bars of 48 pieces, the saved format's
/// limit): a layout with more is omitted from the assembled results.
const MAX_STONES_PER_LAYOUT: usize = 48 * 48 * 48;

/// How many designs a plan job left out or could not use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct SkippedDesigns {
    /// Designs with a measurement row that cannot be planned with (angle-table geometry,
    /// unbounded geometry, or figures that are not usable).
    pub excluded: usize,
    /// Designs of the job's ids the store had no measurement row for.
    pub unmeasured: usize,
    /// Designs skipped because their concave tiers could not be resolved (the desktop's scan
    /// counts these; a store gives none).
    pub concave: usize,
    /// Plannable designs without a usable convex outline: planned as boxes only.
    pub no_outline: usize,
}

/// Why a finished job holds only the stones the cutter locked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LockedOnly {
    /// They use every stone the limit allows.
    SlotsUsed,
    /// Their designs use every design the limit allows, and none of those is a candidate.
    DesignsUsed,
    /// No candidate has a usable design file.
    NoUsableDesign,
    /// The search ended without another stone.
    NothingElseFits,
    /// The time limit came before another stone was found.
    StoppedAtLimit,
}

/// A finished plan job.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct JobRun {
    /// The ranked layouts: the plan's own, then the alternatives of a Preferred rule.
    pub layouts: Vec<RoughLayout>,
    /// The label of each layout ("" for the plan's own, the alternative's name otherwise).
    pub labels: Vec<String>,
    /// How many designs were planned with.
    pub designs: usize,
    /// Whether the plan was stopped before it finished: cancelled, the time limit (then `layouts`
    /// holds what was found), or a planner thread the operating system refused
    /// (`PlanHooks::lane_spawn_failed` tells the last apart).
    pub stopped: bool,
    /// What the job left out or could not use.
    pub skipped: SkippedDesigns,
    /// Whether a second search ran, reserving design slots for the locked stones.
    pub reduced: bool,
    /// Whether layouts were omitted for exceeding the combined stone or design limit.
    pub layouts_omitted: bool,
    /// Set when `layouts` is the one layout of the locked stones alone.
    pub locked_only: Option<LockedOnly>,
}

/// Checks that the job's rough and its locked stones can be planned at all.
///
/// # Errors
///
/// The model's measurement error, or the message for a locked stone with invalid dimensions.
pub fn validate_job(job: &PlanJob) -> Result<(), String> {
    job.model.measure().map(|_| ()).map_err(|e| e.to_string())?;
    if job.locked.iter().any(|stone| {
        stone
            .stone_size_mm
            .iter()
            .any(|size| !size.is_finite() || *size <= 0.0)
    }) {
        return Err("A locked stone has invalid dimensions. Unlock it before re-planning.".into());
    }
    Ok(())
}

/// Reserve space for stones already kept. Zero design slots allows only those same designs.
///
/// # Errors
///
/// The message for locked stones that exceed the settings' stone or design cap.
pub fn leftover_settings(
    settings: &PlanSettings,
    locked_stones: usize,
    locked_designs: usize,
) -> Result<Option<PlanSettings>, String> {
    let caps = settings.caps();
    if locked_stones > caps.max_stones || locked_designs > caps.max_designs {
        return Err("The locked stones exceed the selected stone or design limit. Unlock stones or raise the limit.".into());
    }
    if locked_stones == caps.max_stones {
        return Ok(None);
    }
    let mut remaining = *settings;
    remaining.max_stones = settings
        .max_stones
        .saturating_sub(u8::try_from(locked_stones).unwrap_or(u8::MAX));
    remaining.max_designs = settings.max_designs;
    Ok(Some(remaining))
}

/// Keeps only the locked designs when the locked designs use every design slot.
fn restrict_designs(
    designs: &mut Vec<CandidateDesign>,
    settings: &mut PlanSettings,
    locked: &BTreeSet<i64>,
) {
    if !locked.is_empty() && locked.len() == settings.max_designs_usize() {
        designs.retain(|design| locked.contains(&design.entry_id));
        settings.max_designs = u8::try_from(locked.len()).unwrap_or(u8::MAX);
    }
}

/// The cached extents of the locked stones, after checking each locked stone meets the minimum
/// width under its pose scale.
///
/// # Errors
///
/// The store's message, or the message for a locked stone whose width does not meet the minimum
/// or could not be verified.
pub fn locked_extents(
    store: &dyn DesignStore,
    job: &PlanJob,
    ids: &BTreeSet<i64>,
) -> Result<BTreeMap<i64, StoredSolidExtents>, String> {
    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let ids: Vec<_> = ids.iter().copied().collect();
    let (stored, _) = store.measures(&ids)?;
    for stone in &job.locked {
        let width = stored
            .get(&stone.entry_id)
            .and_then(|row| row.extents)
            .map(|extents| extents.width_caliper * stone.pose.mm_per_unit);
        if width.is_none_or(|width| !width.is_finite() || width + 1e-8 < job.settings.min_width_mm)
        {
            return Err(
                "A locked stone's width does not meet the minimum or could not be verified.".into(),
            );
        }
    }
    Ok(stored.into_owned())
}

/// Whether a layout of the designs `entry_ids`, assembled with `locked_stones` kept stones of
/// the designs `locked`, stays within the stone and design limits of `settings`.
///
/// The locked designs count once, together with the layout's own.
pub fn fits_assembled_caps(
    entry_ids: impl Iterator<Item = i64> + Clone,
    settings: &PlanSettings,
    locked_stones: usize,
    locked: &BTreeSet<i64>,
) -> bool {
    let caps = settings.caps();
    let stones = entry_ids.clone().count().saturating_add(locked_stones);
    if stones > caps.max_stones.min(MAX_STONES_PER_LAYOUT) {
        return false;
    }
    let designs: BTreeSet<i64> = locked.iter().copied().chain(entry_ids).collect();
    designs.len() <= caps.max_designs
}

fn within_assembled_caps(layout: &RoughLayout, job: &PlanJob, locked: &BTreeSet<i64>) -> bool {
    fits_assembled_caps(
        layout.stones.iter().map(|stone| stone.entry_id),
        &job.settings,
        job.locked.len(),
        locked,
    )
}

/// The design slots of the second, reduced search: what the limit leaves after the locked
/// designs, `None` when no design is locked or the locked ones use every slot.
#[must_use]
pub fn reduced_design_slots(settings: &PlanSettings, locked: &BTreeSet<i64>) -> Option<u8> {
    let remaining = settings.max_designs_usize().saturating_sub(locked.len());
    (remaining > 0 && !locked.is_empty())
        .then(|| u8::try_from(remaining).ok())
        .flatten()
}

struct SearchResult {
    layouts: Vec<RoughLayout>,
    alternatives: Vec<OrientationAlternative>,
    reduced: bool,
    excluded: bool,
}

/// One search of the planner: the ranked layouts of an input, `None` when it was stopped.
/// [`run_job`] gives [`plan_with`]; a test gives its own to observe the searches.
pub(super) type Fit<'a> = dyn FnMut(&PlanInput<'_>) -> Option<Vec<RoughLayout>> + 'a;

/// Runs the plan and the Preferred-rule alternatives on `lanes` lanes within the assembled caps;
/// `None` when the hooks stopped the plan (a cancel or a refused planner thread).
fn search(
    input: &PlanInput<'_>,
    job: &PlanJob,
    locked: &BTreeSet<i64>,
    lanes: usize,
    hooks: &dyn PlanHooks,
    fit: &mut Fit<'_>,
) -> Option<SearchResult> {
    let mut search_once =
        |input: &PlanInput<'_>| fit(input).or_else(|| hooks.time_stopped().then(Vec::new));
    let mut settings = *input.settings;
    let mut layouts = search_once(input)?;
    let checked = layouts.len();
    layouts.retain(|layout| within_assembled_caps(layout, job, locked));
    let excluded = layouts.len() != checked;
    let slots = reduced_design_slots(&settings, locked)
        .filter(|_| excluded && layouts.is_empty() && !hooks.time_stopped());
    let reduced = slots.is_some();
    if let Some(slots) = slots {
        settings.max_designs = slots;
        layouts = search_once(&PlanInput {
            settings: &settings,
            ..*input
        })?;
        layouts.retain(|layout| within_assembled_caps(layout, job, locked));
    }
    let mut alternatives = axis::alternatives(
        &PlanInput {
            settings: &settings,
            ..*input
        },
        &layouts,
        lanes,
        hooks,
    )
    .or_else(|| hooks.time_stopped().then(Vec::new))?;
    alternatives.retain(|choice| within_assembled_caps(&choice.layout, job, locked));
    Some(SearchResult {
        layouts,
        alternatives,
        reduced,
        excluded,
    })
}

/// Logs the outlines of the gathered designs that could not be used as they are: cached outlines
/// that no longer match their extents, unusable ones, and repeats of an earlier outline.
fn warn_unusable_outlines(stale: usize, skipped: usize, duplicates: usize) {
    if stale > 0 || skipped > 0 || duplicates > 0 {
        tracing::warn!(
            "Rough planner: {stale} cached outlines no longer match their extents and {skipped} are \
             unusable (those designs are planned as boxes only); {duplicates} repeat an earlier \
             design's outline exactly (fitted once)"
        );
    }
}

/// The one layout that holds only the locked stones, cut by nothing, and why there is no other.
fn kept_stones_run(job: &PlanJob, why: LockedOnly) -> JobRun {
    let mut layout = RoughLayout {
        cut_order: CutOrder::Xyz,
        cut_plan: CutPlan { slabs: Vec::new() },
        stones: Vec::new(),
        total_carat: 0.0,
        total_volume_mm3: 0.0,
        yield_fraction: 0.0,
        exact_fit: false,
    };
    let rough_volume = job.model.measure().ok().map(|measure| measure.volume_mm3);
    append_locked(&mut layout, &job.locked, rough_volume);
    JobRun {
        layouts: vec![layout],
        labels: vec![String::new()],
        locked_only: Some(why),
        ..JobRun::default()
    }
}

/// The layout of the locked stones alone, for a job whose rough was not looked at yet.
///
/// # Errors
///
/// The message for a locked stone whose piece cannot be left out of the rough.
pub fn locked_only_run(
    job: &PlanJob,
    store: &dyn DesignStore,
    why: LockedOnly,
) -> Result<JobRun, String> {
    axis::plan_base(store, job, &[])?;
    Ok(kept_stones_run(job, why))
}

/// The run of a job none of whose candidates can be searched: `usable` is how many of them
/// have a usable design file.
fn designless_run(
    job: &PlanJob,
    store: &dyn DesignStore,
    usable: usize,
    skipped: SkippedDesigns,
) -> Result<JobRun, String> {
    if job.locked.is_empty() {
        return Ok(JobRun {
            skipped,
            ..JobRun::default()
        });
    }
    let why = if usable == 0 {
        LockedOnly::NoUsableDesign
    } else {
        LockedOnly::DesignsUsed
    };
    Ok(JobRun {
        skipped,
        ..locked_only_run(job, store, why)?
    })
}

/// The job's outcome before any search ran: the designs that cannot be planned with have been
/// counted alongside the designs with no measurement row.
fn counted_skipped(
    job: &PlanJob,
    stored: &BTreeMap<i64, StoredSolidExtents>,
    designs: usize,
) -> SkippedDesigns {
    SkippedDesigns {
        excluded: stored.len().saturating_sub(designs),
        unmeasured: job.ids.len().saturating_sub(stored.len()),
        concave: 0,
        no_outline: 0,
    }
}

/// Plans `job` over `store` on `lanes` lanes and assembles the layouts.
///
/// The job loads the measurements of `job.ids` from `store`, drops the designs that cannot be
/// planned with, resolves each design's orientation rule and convex outline, leaves the locked
/// stones' pieces out of the rough, runs the plan and the Preferred-rule alternatives with
/// `hooks` on `lanes` lanes, and puts the layouts in the rough's frame with the locked stones
/// listed in every one. `lanes` of 1 runs everything on the calling thread and starts no thread.
///
/// A job with locked stones that finds no other stone answers with the one layout of the locked
/// stones and says why ([`JobRun::locked_only`]); only a cancelled one answers without a layout.
///
/// # Errors
///
/// The messages a plan that cannot run answers with: an empty candidate list
/// ([`no_candidates_message`]'s text for an unfiltered source), a locked stone with invalid
/// dimensions, locked stones over the settings' caps, a locked stone whose piece cannot be left
/// out of the rough, a rough with an orientation whose material cannot be read, or the store's
/// own read error.
pub fn run_job(
    job: &PlanJob,
    store: &dyn DesignStore,
    lanes: usize,
    hooks: &dyn PlanHooks,
) -> Result<JobRun, String> {
    run_job_with(job, store, lanes, hooks, &mut |input| {
        plan_with(input, lanes, hooks)
    })
}

/// [`run_job`] with the planner search given as `fit`.
///
/// # Errors
///
/// As [`run_job`].
pub(super) fn run_job_with(
    job: &PlanJob,
    store: &dyn DesignStore,
    lanes: usize,
    hooks: &dyn PlanHooks,
    fit: &mut Fit<'_>,
) -> Result<JobRun, String> {
    if job.ids.is_empty() {
        return Err(no_candidates_message(false, 0).to_string());
    }
    validate_job(job)?;
    let locked_ids: BTreeSet<i64> = job.locked.iter().map(|stone| stone.entry_id).collect();
    locked_extents(store, job, &locked_ids)?;
    let Some(mut search_settings) =
        leftover_settings(&job.settings, job.locked.len(), locked_ids.len())?
    else {
        return locked_only_run(job, store, LockedOnly::SlotsUsed);
    };
    let (stored, hulls) = store.measures(&job.ids)?;
    let mut designs = candidates_from(&stored);
    let usable = designs.len();
    let mut skipped = counted_skipped(job, &stored, usable);
    restrict_designs(&mut designs, &mut search_settings, &locked_ids);
    axis::resolve_designs(store, job, &mut designs, (&stored, &hulls))?;
    let rules = rules_by_design(&designs);
    let prepared = prepare_design_hulls_ruled(&stored, &hulls, &|id| rules.get(&id).copied());
    warn_unusable_outlines(prepared.stale, prepared.skipped, prepared.duplicates);
    skipped.no_outline = designs
        .len()
        .saturating_sub(prepared.hulls.len() + prepared.duplicates);
    if designs.is_empty() {
        return designless_run(job, store, usable, skipped);
    }
    let base = axis::plan_base(store, job, &prepared.hulls)?;
    let input = PlanInput {
        model: &base.model,
        settings: &search_settings,
        designs: &designs,
        hulls: &prepared.hulls,
    };
    let Some(found) = search(&input, job, &locked_ids, lanes, hooks, fit) else {
        return Ok(JobRun {
            designs: designs.len(),
            stopped: true,
            skipped,
            ..JobRun::default()
        });
    };
    let stopped = hooks.time_stopped();
    // Without a layout of its own the search has no alternative either.
    if found.layouts.is_empty() && !job.locked.is_empty() {
        let why = if stopped {
            LockedOnly::StoppedAtLimit
        } else {
            LockedOnly::NothingElseFits
        };
        return Ok(JobRun {
            designs: designs.len(),
            stopped,
            skipped,
            reduced: found.reduced,
            layouts_omitted: found.excluded,
            ..kept_stones_run(job, why)
        });
    }
    let rough_volume = job.model.measure().ok().map(|measure| measure.volume_mm3);
    let (layouts, labels) = axis::assemble(
        found.layouts,
        found.alternatives,
        &base,
        &job.locked,
        rough_volume,
    );
    Ok(JobRun {
        layouts,
        labels,
        designs: designs.len(),
        stopped,
        skipped,
        reduced: found.reduced,
        layouts_omitted: found.excluded,
        locked_only: None,
    })
}
