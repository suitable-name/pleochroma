//! The one scoring path of a finished design: solve, check it closes, measure it, count
//! what is hard to cut, score it under the grading tray and (on request) average the tilt.
//!
//! The one-tier sweep, the two-tier sweep and the live deltas all score through here, so a
//! figure never depends on which of them asked for it.
//!
//! The stone is scored as the render shows it: its concave tools cut out, and its frosted
//! facets and frosted girdle ([`Design::facet_finishes_from_solved`] of the design being
//! scored) scattering the light. A polished design has no finishes, so it is scored as a
//! plain stone.
//!
//! A concave tool that cuts clean through the stone makes the row or cell invalid: the
//! optics would be traced on a stone with a hole. A tool that misses the stone or sits
//! wholly inside it keeps the row valid and is noted.
//!
//! Why a design gives no stone is a typed [`NoStoneReason`]; its sentence is what a row or
//! a cell shows for that outcome.

use super::{RowMetrics, SweepOptions, TiltAverages, rows::count_warnings};
use crate::{
    material_lookup::StoneMaterial,
    metric_deltas::{any_axis_profile_measured, average_axis_profiles},
    rating::{self, PreparedStone},
    solve_policy::solve_cancellably,
};
use pleochroma::{
    color::metrics::{AxisProfile, GemOpticalMetrics, StoneOutline},
    geometry::{
        meet_solver::{SolveError, SolvedTier},
        stone_metrics::measure_solid,
    },
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{Design, DesignSolveError, ManufacturabilityWarning, volumetric_yield};
use std::{
    fmt,
    sync::atomic::{AtomicBool, Ordering},
};

/// The scoring was stopped by the cancel flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

/// Where one score is taken, as the sentences of a row or a cell name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// One tier's angle sweep: "at this angle".
    Angle,
    /// A two-tier grid: "at this pair of angles".
    Pair,
}

impl Place {
    /// The words a sentence uses for this place.
    pub(super) const fn words(self) -> &'static str {
        match self {
            Self::Angle => "at this angle",
            Self::Pair => "at this pair of angles",
        }
    }
}

/// What a sweep hands to one row's or cell's score: the rough's volume, the threads its tilt
/// average gets and where the figures are taken.
#[derive(Debug, Clone, Copy)]
pub(super) struct SweepInputs {
    /// The rough's volume, for the yield.
    pub(super) preform_volume: Option<f64>,
    /// The threads the tilt average gets: `None` leaves it to the tracer's own pool (a
    /// one-worker sweep); `Some(1)` runs it on the calling thread, which a sweep with several
    /// workers gives it so the workers are the only pool.
    pub(super) tilt_threads: Option<usize>,
    /// Where the figures are taken: at one angle or at a pair of angles.
    pub(super) place: Place,
}

/// Why a finished design gave no stone to score. Its `Display` is the sentence a row or a
/// cell shows for that outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoStoneReason {
    /// The design does not solve, or its stone cannot be prepared for measuring; the string
    /// is the whole sentence.
    DoesNotSolve(String),
    /// The solver could not place this many tiers.
    TiersNotPlaced(usize),
    /// The facets do not close into a stone at this angle.
    DoesNotClose,
    /// The stone cannot be measured at this angle.
    CannotMeasure,
    /// The design has more planes than the solver and the tracer take; the string is the
    /// whole sentence.
    TooManyPlanes(String),
    /// The masts supplied with the design do not have one entry per tier any more.
    StaleSolve,
    /// A concave tool cuts clean through the stone.
    ToolBreaksThrough,
    /// The carved stone does not close or has no measurable volume; the string is the whole
    /// sentence.
    CarvedStoneOpen(String),
}

impl NoStoneReason {
    /// The sentence a sweep row or cell shows for this reason; `place` names where the
    /// figures were taken ("at this angle" or "at this pair of angles").
    fn sentence(&self, place: Place) -> String {
        match self {
            Self::DoesNotSolve(sentence)
            | Self::TooManyPlanes(sentence)
            | Self::CarvedStoneOpen(sentence) => sentence.clone(),
            Self::TiersNotPlaced(failed) => format!(
                "The solver could not place {failed} tier{}.",
                if *failed == 1 { "" } else { "s" }
            ),
            Self::DoesNotClose => "The facets do not close into a stone at this angle.".to_owned(),
            Self::CannotMeasure => "The stone cannot be measured at this angle.".to_owned(),
            Self::StaleSolve => "The solve is out of date: solve the design again.".to_owned(),
            Self::ToolBreaksThrough => {
                format!("A concave tool cuts through the stone {}.", place.words())
            }
        }
    }
}

impl fmt::Display for NoStoneReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.sentence(Place::Angle))
    }
}

impl std::error::Error for NoStoneReason {}

/// What one scoring run found: a scored stone, or why there was none.
#[derive(Debug, Clone, PartialEq)]
pub enum ScoreOutcome {
    /// The design gave a stone; its figures and, when asked for and kept, its tilt profiles.
    /// Boxed: by far the largest variant (`clippy::large_enum_variant`).
    Scored(Box<ScoredDesign>),
    /// The design gave no stone, and why.
    NoStone(NoStoneReason),
}

/// Solves and scores `scratch` (a clone already set to the angles to try).
///
/// `Ok(None)` is a design that gives no stone (the reason's sentence is pushed to `notes`);
/// `Err(Cancelled)` is a cancelled solve or tilt average. `request` carries the rough's
/// volume, the threads the tilt average gets and the words the notes name the place with.
/// `notes` also receives the remarks about facets to watch (vanishing, undersized, missed
/// and enclosed tools).
pub(super) fn score_clone(
    scratch: &Design,
    material: &StoneMaterial,
    options: &SweepOptions,
    request: SweepInputs,
    cancel: &AtomicBool,
    notes: &mut Vec<String>,
) -> Result<Option<RowMetrics>, Cancelled> {
    let ctx = Context {
        material: ScoringMaterial::Selection(material),
        options,
        preform_volume: request.preform_volume,
        tilt_threads: request.tilt_threads,
        place: request.place,
        keep_profiles: false,
        cancel,
    };
    match score_inner(scratch, None, &ctx, notes)? {
        ScoreOutcome::Scored(scored) => Ok(Some(scored.metrics)),
        ScoreOutcome::NoStone(reason) => {
            notes.push(reason.sentence(request.place));
            Ok(None)
        }
    }
}

/// Scores one finished design at its current angles. The resolved selection
/// is sized for the actual solve, including when a caller supplies the masts.
///
/// When `solved` is `Some` its masts are used and nothing is solved (a worker that only
/// scores never solves); the list must have one entry per tier of `design`, or the outcome
/// is [`ScoreOutcome::NoStone`] with [`NoStoneReason::StaleSolve`]. When it is `None` the
/// design is solved first. The tilt average (when `options` asks for it) is left to the
/// tracer's own threads.
///
/// The outcome is [`ScoreOutcome::Scored`] with the figures (and the tilt profiles the
/// average was taken from, when a tilt average was asked for) or [`ScoreOutcome::NoStone`]
/// with why the design gave no stone.
///
/// # Errors
///
/// [`Cancelled`] when `cancel` was set during the solve or the tilt average.
pub fn score_design(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    material: &StoneMaterial,
    options: &SweepOptions,
    cancel: &AtomicBool,
) -> Result<ScoreOutcome, Cancelled> {
    score_design_with_profiles(design, solved, material, options, cancel)
}

/// A scored design: its figures and, when asked for, the tilt profiles they were averaged from.
#[derive(Debug, Clone, PartialEq)]
pub struct ScoredDesign {
    /// The figures, the tilt average (when `options` asked for it) included.
    pub metrics: RowMetrics,
    /// The four 181-point tilt profiles the tilt average is the all-tilts mean of; `None` when
    /// `options` asked for no tilt average or no profile was measured.
    pub profiles: Option<Vec<AxisProfile>>,
}

/// [`score_design`] that also hands back the tilt profiles of the one sweep it ran.
///
/// The profiles and the average are one measurement of one stone: the stone's fan extent is
/// measured once for the pose figures and the sweep together, so a caller that wants both never
/// scores the design a second time. The masts of `solved`, when given, must have one entry
/// per tier of `design`, or the outcome is [`ScoreOutcome::NoStone`] with
/// [`NoStoneReason::StaleSolve`].
///
/// # Errors
///
/// [`Cancelled`] when `cancel` was set during the solve or the tilt average.
pub fn score_design_with_profiles(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    material: &StoneMaterial,
    options: &SweepOptions,
    cancel: &AtomicBool,
) -> Result<ScoreOutcome, Cancelled> {
    score_single(
        design,
        solved,
        ScoringMaterial::Selection(material),
        options,
        cancel,
    )
}

/// Scores one checked solve with a gem already oriented and sized by the caller.
///
/// The gem is sized for these exact masts and used unchanged for both pose and tilt.
/// Use [`score_design_with_profiles`] to size a selection for a new geometry. `solved` must
/// have one entry per tier of `design`, or the outcome is [`ScoreOutcome::NoStone`] with
/// [`NoStoneReason::StaleSolve`].
///
/// # Errors
///
/// [`Cancelled`] when `cancel` was set before scoring or during the tilt average.
pub fn score_prepared_design_with_profiles(
    design: &Design,
    solved: &[SolvedTier],
    material: &GemMaterial,
    options: &SweepOptions,
    cancel: &AtomicBool,
) -> Result<ScoreOutcome, Cancelled> {
    score_single(
        design,
        Some(solved),
        ScoringMaterial::Prepared(material),
        options,
        cancel,
    )
}

#[derive(Clone, Copy)]
enum ScoringMaterial<'a> {
    Selection(&'a StoneMaterial),
    Prepared(&'a GemMaterial),
}

fn score_single(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    material: ScoringMaterial<'_>,
    options: &SweepOptions,
    cancel: &AtomicBool,
) -> Result<ScoreOutcome, Cancelled> {
    if cancel.load(Ordering::Acquire) {
        return Err(Cancelled);
    }
    let ctx = Context {
        material,
        options,
        preform_volume: measure_solid(&design.preform.planes()).map(|solid| solid.volume),
        tilt_threads: None,
        place: Place::Angle,
        keep_profiles: true,
        cancel,
    };
    score_inner(design, solved, &ctx, &mut Vec::new())
}

/// What one scoring run shares: the material and options, the rough's volume, the tilt
/// threads, where the figures are taken, whether the profiles are kept and the cancel
/// flag.
struct Context<'a> {
    material: ScoringMaterial<'a>,
    options: &'a SweepOptions,
    preform_volume: Option<f64>,
    tilt_threads: Option<usize>,
    place: Place,
    keep_profiles: bool,
    cancel: &'a AtomicBool,
}

/// The body of [`score_clone`] and the scoring entries: a scored stone or why none came
/// out. `notes` receives the remarks about facets to watch.
fn score_inner(
    scratch: &Design,
    given: Option<&[SolvedTier]>,
    ctx: &Context<'_>,
    notes: &mut Vec<String>,
) -> Result<ScoreOutcome, Cancelled> {
    let Context {
        material,
        options,
        preform_volume,
        tilt_threads,
        place,
        keep_profiles,
        cancel,
    } = *ctx;
    let cancelled = || cancel.load(Ordering::Acquire);
    let check = || if cancelled() { Err(Cancelled) } else { Ok(()) };
    check()?;
    let own: Vec<SolvedTier>;
    let solved: &[SolvedTier] = if let Some(masts) = given {
        if masts.len() != scratch.tiers.len() {
            return Ok(ScoreOutcome::NoStone(NoStoneReason::StaleSolve));
        }
        masts
    } else {
        own = match solve_cancellably(scratch, cancel) {
            Ok(solved) => solved,
            Err(DesignSolveError::Solve(SolveError::Cancelled)) => return Err(Cancelled),
            Err(error) => {
                return Ok(ScoreOutcome::NoStone(NoStoneReason::DoesNotSolve(format!(
                    "The design does not solve: {error}"
                ))));
            }
        };
        &own
    };
    check()?;
    let prepared = PreparedStone::prepare(scratch, solved);
    check()?;
    let prepared = match prepared {
        Ok(stone) => stone,
        Err(reason) => return Ok(ScoreOutcome::NoStone(reason)),
    };
    let warnings = prepared.manufacturability(scratch, solved);
    check()?;
    let place_words = place.words();
    let warning_count = count_warnings(&warnings, place_words, notes);
    if warnings
        .iter()
        .any(|warning| matches!(warning, ManufacturabilityWarning::ToolBreaksThrough { .. }))
    {
        return Ok(ScoreOutcome::NoStone(NoStoneReason::ToolBreaksThrough));
    }
    // The pose and tilt measurements share the outline of the finished stone.
    let stone = prepared.finished();
    let outline = StoneOutline::measure(stone.geometry().planes);
    let stone = stone.with_outline(&outline);
    let rated;
    let material = match material {
        ScoringMaterial::Selection(selection) => {
            rated = selection.rated(scratch, stone.geometry().planes);
            &rated
        }
        ScoringMaterial::Prepared(gem) => gem,
    };
    let fast = rating::table_up_while(stone, material, &cancelled).ok_or(Cancelled)?;
    if !fast.measured || !fast.fire_and_scintillation_measured {
        return Ok(ScoreOutcome::NoStone(NoStoneReason::DoesNotSolve(
            "The optical figures could not be measured at this angle.".to_owned(),
        )));
    }
    let volume = prepared.volume();
    let (tilt, profiles) = if options.tilt_average {
        // The same measurement the Compare window takes, stopped by the cancel flag.
        // A stone with no geometry has no measured tilt curves: the row carries no tilt
        // average instead of the placeholder one.
        let axes = match rating::tilt_profiles(stone, material, tilt_threads, &mut |_| {
            !cancel.load(Ordering::Relaxed)
        }) {
            Ok(Some(axes)) => axes,
            Ok(None) => return Err(Cancelled),
            Err(error) => {
                // No pose ran: the row is not scored, and its note says why.
                return Ok(ScoreOutcome::NoStone(NoStoneReason::DoesNotSolve(format!(
                    "The tilt average could not be measured: {error}."
                ))));
            }
        };
        let average = average_axis_profiles(&axes);
        let kept = (keep_profiles && any_axis_profile_measured(&axes)).then_some(axes);
        (average, kept)
    } else {
        (None, None)
    };
    let yield_pct = preform_volume
        .and_then(|preform| volumetric_yield(volume, preform))
        .map(|fraction| fraction * 100.0);
    check()?;
    let metrics =
        RowMetrics::of_rating(&fast, yield_pct, warning_count, prepared.has_girdle(), tilt);
    Ok(ScoreOutcome::Scored(Box::new(ScoredDesign {
        metrics,
        profiles,
    })))
}

impl RowMetrics {
    /// The row of a rated stone: the figures of its table-up `rating` beside what was
    /// measured of the stone itself. Every figure of the rating is copied, an absent one as
    /// absent.
    pub(crate) const fn of_rating(
        rating: &GemOpticalMetrics,
        yield_pct: Option<f64>,
        warning_count: usize,
        has_girdle: bool,
        tilt: Option<TiltAverages>,
    ) -> Self {
        Self {
            brilliance_pct: rating.brilliance_pct,
            windowing_pct: rating.windowing_pct,
            extinction_pct: rating.extinction_pct,
            fire_index: rating.fire_index,
            scintillation_pct: rating.scintillation_pct,
            yield_pct,
            warning_count,
            has_girdle,
            tilt,
            aset: rating.aset,
            active_energy: rating.active_energy,
            budget: rating.budget,
            appearance: rating.appearance,
            ladder: rating.ladder,
            fire_unpaired_pct: rating.fire_unpaired_pct,
            fire_spread_deg: rating.fire_spread_deg,
            rock_difference: rating.rock_difference,
        }
    }
}

#[cfg(test)]
mod frosted_tests;
#[cfg(test)]
mod tests;
