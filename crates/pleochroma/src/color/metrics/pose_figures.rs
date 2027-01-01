//! The figures of one pose: one trace of the stone and any number of sums over it.
//!
//! [`trace_pose_set`] does all the tracing and knows no lighting. [`sum_pose_figures`] reads
//! every figure of a kept [`PoseTrace`] under one sky and head. [`evaluate_pose_figures`] is the
//! two in a row, so a kept trace and a fresh evaluation run one code and give the same bits.
//!
//! A trace runs on the calling thread and starts no other: the figures are asked for from
//! worker pools, which split the work among their poses.

use super::{
    doubling::DoublingSink,
    evaluate::MetricsWanted,
    finished::FinishedStone,
    ledger::{
        AppearanceSink, BudgetSink, EnergyReading, EnergyRecord, Head, HeadLadder, LeafSpreads,
        Ledger, LightnessGrid, LightnessReading, LightnessSink, PoseFrame, PoseTraceError,
        RockStack, RockTurns, Sky, ZoneSink, fire_figures, ladder_pairs, leaf_spreads,
        leaf_spreads_while, rock_difference, rock_lightness, scintillation_pct, trace_pose,
        trace_pose_ledger, trace_pose_ledger_cancellable, trace_rock_turns_while,
    },
    model::{FACE_GRID, ROCK_DEG},
    pattern::MAX_PATTERN_GRID,
    prepared::PreparedEval,
    stone_arena::StoneArena,
    tone::{ToneAccumulator, sink::ToneSink},
    types::{
        ActiveEnergy, DLineMetrics, FireAndScintillation, ObservedOpticalMetrics, RayCounts,
        ray_coverage,
    },
};
use crate::{
    observation::{Observation, ObservationCoverage, ObservationReason, ObservationStatus},
    optics::materials::GemMaterial,
};
use glam::DVec3;

/// The workers of one trace: the calling thread alone.
const THREADS: Option<usize> = Some(1);

/// The status of a stone that has nothing to trace.
const NO_GEOMETRY: ObservationStatus =
    ObservationStatus::Unavailable(ObservationReason::NoGeometry);

/// What [`trace_pose_set`] kept of one pose of one stone, to be summed under any light.
///
/// It owns everything the sums read, so a sum cannot meet another stone, grid or material than
/// the trace did.
#[derive(Debug)]
pub struct PoseTrace {
    /// The set that was asked for.
    wanted: MetricsWanted,
    /// The traces, or why there are none.
    traced: Result<Box<TracedPose>, ObservationStatus>,
}

/// The traces of one pose.
#[derive(Debug)]
struct TracedPose {
    /// The view of the pose.
    ledger: Ledger,
    /// The turned views of the rock and the color spreads of the strong leaves, where the set
    /// asks for Fire and Scintillation.
    rock: Option<(RockTurns, LeafSpreads)>,
}

impl PoseTrace {
    /// The trace of a request that was not traced.
    const fn refused(wanted: MetricsWanted, status: ObservationStatus) -> Self {
        Self {
            wanted,
            traced: Err(status),
        }
    }
}

/// Why a request is refused before anything is prepared for it or allocated: a grid outside
/// [`1..=MAX_PATTERN_GRID`](MAX_PATTERN_GRID), or a camera angle that is no number.
pub(super) fn refusal((yaw, pitch): (f32, f32), grid: u16) -> Option<ObservationStatus> {
    if !(1..=MAX_PATTERN_GRID).contains(&grid) {
        Some(ObservationStatus::Failed(ObservationReason::InvalidInput))
    } else if !(yaw.is_finite() && pitch.is_finite()) {
        Some(ObservationStatus::Failed(ObservationReason::NonFinite))
    } else {
        None
    }
}

/// The status of a pose the tracer refused.
pub(super) const fn status_of(error: PoseTraceError) -> ObservationStatus {
    match error {
        PoseTraceError::Grid(_) => ObservationStatus::Failed(ObservationReason::InvalidInput),
        PoseTraceError::NoSolid => NO_GEOMETRY,
    }
}

/// Traces the view of `stone`, made of `material`, at the camera angles `pose` (yaw and pitch
/// in radians) on a `grid` x `grid` square.
///
/// With Fire and Scintillation in `wanted` this traces five views, the pose and the four turned
/// views of its rock; without, one. A request that cannot be traced gives a trace whose sums
/// carry no numbers and say why.
///
/// # Panics
///
/// Never in practice: a trace gives no answer only when it is cancelled, and this one is not.
#[must_use]
pub fn trace_pose_set(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    pose: (f32, f32),
    grid: u16,
    wanted: MetricsWanted,
) -> PoseTrace {
    trace_pose_set_while(stone, material, pose, grid, wanted, None)
        .expect("an uncancellable pose trace runs to completion")
}

/// Traces the same pose and anchored turns as [`trace_pose_set`].
///
/// Returns `None` if cancelled, without a partial pose. An invalid or empty stone still
/// yields the same unmeasured trace as the ordinary call.
#[must_use]
pub fn trace_pose_set_cancellable(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    pose: (f32, f32),
    grid: u16,
    wanted: MetricsWanted,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<PoseTrace> {
    trace_pose_set_while(stone, material, pose, grid, wanted, Some(cancelled))
}

fn trace_pose_set_while(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    pose: (f32, f32),
    grid: u16,
    wanted: MetricsWanted,
    cancelled: Option<&(dyn Fn() -> bool + Sync)>,
) -> Option<PoseTrace> {
    if cancelled.is_some_and(|stop| stop()) {
        return None;
    }
    if let Some(status) = refusal(pose, grid) {
        return Some(PoseTrace::refused(wanted, status));
    }
    let Some(eval) = PreparedEval::new_finished(stone, material) else {
        return (!cancelled.is_some_and(|stop| stop()))
            .then(|| PoseTrace::refused(wanted, NO_GEOMETRY));
    };
    trace_prepared_while(eval.stone(), &eval, pose, grid, wanted, cancelled)
}

/// [`trace_pose_set`] with the preparation the caller holds; `stone` is the geometry of `eval`.
pub(super) fn trace_pose_set_prepared(
    stone: StoneArena<'_>,
    eval: &PreparedEval<'_>,
    pose: (f32, f32),
    grid: u16,
    wanted: MetricsWanted,
) -> PoseTrace {
    trace_prepared_while(stone, eval, pose, grid, wanted, None)
        .expect("an uncancellable pose trace runs to completion")
}

fn trace_prepared_while(
    stone: StoneArena<'_>,
    eval: &PreparedEval<'_>,
    pose: (f32, f32),
    grid: u16,
    wanted: MetricsWanted,
    cancelled: Option<&(dyn Fn() -> bool + Sync)>,
) -> Option<PoseTrace> {
    if cancelled.is_some_and(|stop| stop()) {
        return None;
    }
    if let Some(status) = refusal(pose, grid) {
        return Some(PoseTrace::refused(wanted, status));
    }
    let traced = trace_ledgers(stone, eval, pose, grid, wanted, cancelled);
    if cancelled.is_some_and(|stop| stop()) {
        return None;
    }
    let traced = match traced {
        Ok(traced) => Ok(Box::new(traced?)),
        Err(error) => Err(status_of(error)),
    };
    Some(PoseTrace { wanted, traced })
}

fn trace_ledgers(
    stone: StoneArena<'_>,
    eval: &PreparedEval<'_>,
    pose: (f32, f32),
    grid: u16,
    wanted: MetricsWanted,
    cancelled: Option<&(dyn Fn() -> bool + Sync)>,
) -> Result<Option<TracedPose>, PoseTraceError> {
    // The tone of a pleochroic or zoned stone reads the path of every leaf per axis and zone.
    let keeps_paths = eval.tone_accumulator().wants_principal_paths();
    let center = cancelled.map_or_else(
        || trace_pose_ledger(eval, pose.0, pose.1, grid, THREADS, keeps_paths).map(Some),
        |stop| trace_pose_ledger_cancellable(eval, pose, grid, false, THREADS, keeps_paths, stop),
    );
    let Some(ledger) = center? else {
        return Ok(None);
    };
    let rock = if wanted.fire_and_scintillation {
        let Some(turns) = trace_rock_turns_while(eval, &ledger, ROCK_DEG, THREADS, cancelled)? else {
            return Ok(None);
        };
        let spreads = cancelled.map_or_else(
            || Some(leaf_spreads(stone, eval, &ledger)),
            |stop| leaf_spreads_while(stone, eval, &ledger, stop),
        );
        let Some(spreads) = spreads else {
            return Ok(None);
        };
        Some((turns, spreads))
    } else {
        None
    };
    Ok(Some(TracedPose { ledger, rock }))
}

/// The figures of `trace` under `sky` with the head `head`.
///
/// # Panics
///
/// Never in practice: a sum gives no answer only when it is cancelled, and this one is not.
#[must_use]
pub fn sum_pose_figures(trace: &PoseTrace, sky: &Sky, head: Head) -> ObservedOpticalMetrics {
    sum_pose_figures_while(trace, sky, head, || false)
        .expect("an uncancellable sum runs to completion")
}

/// Sums a complete trace under its new light, discarding the answer if cancelled.
#[must_use]
pub fn sum_pose_figures_while(
    trace: &PoseTrace,
    sky: &Sky,
    head: Head,
    cancelled: impl Fn() -> bool,
) -> Option<ObservedOpticalMetrics> {
    if cancelled() {
        return None;
    }
    let result = match &trace.traced {
        Ok(traced) => sum_traced(traced, sky, head, &cancelled)?,
        Err(status) => without_numbers(trace.wanted, ObservationCoverage::new(*status, 0, 0)),
    };
    (!cancelled()).then_some(result)
}

/// The figures of one pose of `stone`, made of `material`, under `sky` and `head`.
///
/// They are those [`sum_pose_figures`] gives for the [`trace_pose_set`] of the same request,
/// bit for bit.
#[must_use]
pub fn evaluate_pose_figures(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    pose: (f32, f32),
    grid: u16,
    sky: &Sky,
    head: Head,
    wanted: MetricsWanted,
) -> ObservedOpticalMetrics {
    let refused = |status| without_numbers(wanted, ObservationCoverage::new(status, 0, 0));
    if let Some(status) = refusal(pose, grid) {
        return refused(status);
    }
    PreparedEval::new_finished(stone, material).map_or_else(
        || refused(NO_GEOMETRY),
        |eval| evaluate_pose_figures_prepared(eval.stone(), &eval, pose, grid, sky, head, wanted),
    )
}

/// [`evaluate_pose_figures`] with the preparation the caller holds; `stone` is the geometry of
/// `eval`.
pub(super) fn evaluate_pose_figures_prepared(
    stone: StoneArena<'_>,
    eval: &PreparedEval<'_>,
    pose: (f32, f32),
    grid: u16,
    sky: &Sky,
    head: Head,
    wanted: MetricsWanted,
) -> ObservedOpticalMetrics {
    sum_pose_figures(
        &trace_pose_set_prepared(stone, eval, pose, grid, wanted),
        sky,
        head,
    )
}

/// The lightness of every cell of the pose of `trace` under `sky` and `head`.
///
/// Its [`LightnessGrid::contrast`] is the Contrast [`sum_pose_figures`] returns for the same
/// trace, sky and head, bit for bit. `None` for a trace without a view and for a pose without
/// a cell that has a value.
#[must_use]
pub fn pose_lightness_grid(trace: &PoseTrace, sky: &Sky, head: Head) -> Option<LightnessGrid> {
    let traced = trace.traced.as_ref().ok()?;
    lightness_of(&traced.ledger, sky, head).grid
}

/// The observation of a pose under a light that gives white paper none: there is no reference
/// to measure against, and nothing is traced.
pub(super) fn unreferenced(wanted: MetricsWanted) -> ObservedOpticalMetrics {
    let coverage = ObservationCoverage::unavailable(ObservationReason::MissingReference, 0);
    without_numbers(wanted, coverage)
}

/// `accumulator` filled with the leaves of the kept view of `trace` under `sky` and `head`;
/// `None` for a trace without a view.
pub(super) fn tone_of_trace(
    trace: &PoseTrace,
    sky: &Sky,
    head: Head,
    accumulator: ToneAccumulator,
) -> Option<ToneAccumulator> {
    let ledger = &trace.traced.as_ref().ok()?.ledger;
    let mut sink = ToneSink::new(accumulator, sky.clone(), head, ledger.eye);
    ledger.replay(&mut sink);
    Some(sink.into_accumulator())
}

/// The lightness of the cells of one view of the stone of `eval`, traced straight into the
/// sink of the grid without a kept ledger: the grid [`pose_lightness_grid`] gives for a kept
/// trace of the same view.
pub(super) fn traced_lightness_grid(
    eval: &PreparedEval<'_>,
    pose: (f32, f32),
    sky: &Sky,
    head: Head,
) -> Option<LightnessGrid> {
    if refusal(pose, FACE_GRID).is_some() {
        return None;
    }
    let (yaw, pitch) = pose;
    // Subtracted from zero so that no component is a negative zero, as in a ledger.
    let eye = (DVec3::ZERO - PoseFrame::of(yaw, pitch).forward).as_vec3();
    let mut sink = LightnessSink::new(FACE_GRID, eye, sky.clone(), head);
    trace_pose(eval, yaw, pitch, FACE_GRID, THREADS, &mut sink).ok()?;
    sink.finish().grid
}

/// The observation of a pose without a figure: `coverage` says why.
fn without_numbers(wanted: MetricsWanted, coverage: ObservationCoverage) -> ObservedOpticalMetrics {
    ObservedOpticalMetrics {
        d_line: Observation::new(None, coverage),
        fire_and_scintillation: if wanted.fire_and_scintillation {
            Observation::new(None, coverage)
        } else {
            Observation::unavailable(ObservationReason::NotRequested, coverage.expected_samples)
        },
    }
}

/// The coverage of a pose: its population is the cells on the stone, and a sample is a cell
/// whose leaves and light are finite. The energy sums count both, for every figure.
pub(super) const fn coverage_of(energy: &EnergyReading) -> ObservationCoverage {
    ray_coverage(RayCounts {
        expected: energy.on_stone,
        hit: energy.on_stone,
        valid: energy.samples,
        invalid: energy.on_stone.saturating_sub(energy.samples),
    })
}

/// Every figure of a traced pose.
fn sum_traced(
    traced: &TracedPose,
    sky: &Sky,
    head: Head,
    cancelled: &impl Fn() -> bool,
) -> Option<ObservedOpticalMetrics> {
    let ledger = &traced.ledger;
    // The pose's own sky and head alone: a rung of the ladder takes no part in these sums.
    let mut sink = BudgetSink::new(ledger.eye, [(sky.clone(), head)]);
    ledger.replay(&mut sink);
    let energy = sink.finish();
    if cancelled() {
        return None;
    }
    let coverage = coverage_of(&energy);
    let values = energy
        .records
        .as_deref()
        .and_then(<[_]>::first)
        .and_then(|record| d_line_values(ledger, energy.on_stone, record));
    if cancelled() {
        return None;
    }
    Some(ObservedOpticalMetrics {
        d_line: Observation::new(values, coverage),
        fire_and_scintillation: traced.rock.as_ref().map_or_else(
            || Observation::unavailable(ObservationReason::NotRequested, coverage.expected_samples),
            |rock| fire_of(ledger, rock, sky, head, coverage),
        ),
    })
}

/// The figures of the view under the sky and head of `record`, the energy sums of that view,
/// which has `on_stone` cells on the stone.
///
/// `None` when a sink counted other cells or other samples than the energy sums did, since its
/// figure would be a mean over another face.
fn d_line_values(ledger: &Ledger, on_stone: u32, record: &EnergyRecord) -> Option<DLineMetrics> {
    let (sky, head) = (&record.sky, record.head);
    let mut areas = AppearanceSink::new(ledger.eye, sky.clone(), head);
    ledger.replay(&mut areas);
    let areas = areas.finish();
    let lightness = lightness_of(ledger, sky, head);
    // Without a value there is no Contrast and so no zone record, not a Contrast of zero.
    let contrast = lightness.grid.as_ref()?.contrast();
    let mut zones = ZoneSink::new(ledger.eye);
    ledger.replay(&mut zones);
    let zones = zones.finish(contrast);
    let counted = [
        (areas.on_stone, areas.counts.samples()),
        (lightness.on_stone, lightness.samples),
        (zones.on_stone, zones.samples),
    ];
    if counted
        .iter()
        .any(|&count| count != (on_stone, record.samples))
    {
        return None;
    }
    let appearance = areas.appearance?;
    let mut doubling = DoublingSink::new(sky.clone(), head, ledger.eye);
    ledger.replay(&mut doubling);
    Some(DLineMetrics {
        brilliance_pct: record.brilliance_pct,
        windowing_pct: appearance.window_pct,
        extinction_pct: appearance.extinct_pct,
        doubling_arcmin: doubling.finish(),
        aset: zones.shares?,
        active_energy: Some(ActiveEnergy::from(record)),
        budget: record.budget,
        appearance: Some(appearance),
        ladder: ladder_of(ledger, sky, record.samples),
    })
}

/// The lightness of the cells of a view under `sky` and `head`.
fn lightness_of(ledger: &Ledger, sky: &Sky, head: Head) -> LightnessReading {
    let mut sink = LightnessSink::new(ledger.grid, ledger.eye, sky.clone(), head);
    ledger.replay(&mut sink);
    sink.finish()
}

/// The head ladder of a view under `sky`; `None` for a sky that has none, and when a rung
/// counted other samples than the pose's own sums did (`samples`).
fn ladder_of(ledger: &Ledger, sky: &Sky, samples: u32) -> Option<HeadLadder> {
    let mut sink = BudgetSink::new(ledger.eye, ladder_pairs(sky)?);
    ledger.replay(&mut sink);
    let reading = sink.finish();
    if reading.samples != samples {
        return None;
    }
    HeadLadder::from_records(&reading.records?)
}

/// Fire, Scintillation and the rock difference of a view and its rock.
fn fire_of(
    ledger: &Ledger,
    (turns, spreads): &(RockTurns, LeafSpreads),
    sky: &Sky,
    head: Head,
    coverage: ObservationCoverage,
) -> Observation<FireAndScintillation> {
    let stack = RockStack {
        center: ledger,
        turns,
    };
    let lightness = rock_lightness(&stack, sky, head);
    let values = fire_figures(ledger, spreads, sky, head).map(|fire| FireAndScintillation {
        fire_index: fire.fire,
        scintillation_pct: scintillation_pct(&lightness),
        fire_unpaired_pct: Some(fire.unpaired_pct),
        fire_spread_deg: fire.spread_deg,
        rock_difference: rock_difference(&lightness),
    });
    Observation::new(values, coverage)
}

mod shifted;
pub use shifted::{CellOverlap, evaluate_pose_list, trace_pose_set_shifted};

#[cfg(feature = "figure-cell-probe")]
mod cell_probe;
#[cfg(feature = "figure-cell-probe")]
pub use {cell_probe::FigurePoseProbe, shifted::evaluate_pose_list_with_probe};

#[cfg(test)]
mod tests;
