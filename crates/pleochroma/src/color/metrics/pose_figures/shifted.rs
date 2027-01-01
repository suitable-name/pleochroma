//! The same poses on the grid shifted by half a cell, for the comparison of the two grids.
//!
//! No shown figure comes from here. A caller that reports how steady a figure is sums the
//! trace of [`trace_pose_set`](super::trace_pose_set) and the one of
//! [`trace_pose_set_shifted`] under one light and reads the difference.

use super::{
    super::{
        evaluate::MetricsWanted,
        finished::FinishedStone,
        ledger::{
            Head, Ledger, PoseFrame, PoseTraceError, RockTurns, Sky, leaf_spreads,
            trace_pose_shifted, trace_rock_stack_shifted,
        },
        model::ROCK_DEG,
        pose_batch::{resolve_threads, run_interleaved},
        prepared::PreparedEval,
        stone_arena::StoneArena,
        types::ObservedOpticalMetrics,
    },
    NO_GEOMETRY, PoseTrace, THREADS, TracedPose, refusal, status_of, sum_pose_figures,
    trace_pose_set_prepared,
};
use crate::optics::materials::GemMaterial;

/// How the cells of the two traces of one view lie on the stone.
///
/// The cells of the two grids are not the same spots; a cell is counted as common when the
/// cell with its place in the grid meets the stone in both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellOverlap {
    /// Cells of the first trace on the stone.
    pub first: u32,
    /// Cells of the second trace on the stone.
    pub second: u32,
    /// Places in the grid that are on the stone in both.
    pub common: u32,
}

impl PoseTrace {
    /// The cells of this trace and of `other` on the stone; `None` when either was not traced
    /// or the two have grids of different sizes.
    #[must_use]
    pub fn cell_overlap(&self, other: &Self) -> Option<CellOverlap> {
        let first = &self.traced.as_ref().ok()?.ledger;
        let second = &other.traced.as_ref().ok()?.ledger;
        if first.grid != second.grid {
            return None;
        }
        let count = |ledger: &Ledger| {
            let on_stone = ledger.cells.iter().filter(|cell| cell.on_stone).count();
            u32::try_from(on_stone).unwrap_or(u32::MAX)
        };
        let common = first
            .cells
            .iter()
            .zip(&second.cells)
            .filter(|(a, b)| a.on_stone && b.on_stone)
            .count();
        Some(CellOverlap {
            first: count(first),
            second: count(second),
            common: u32::try_from(common).unwrap_or(u32::MAX),
        })
    }
}

/// [`trace_pose_set`](super::trace_pose_set) with every view on the grid shifted by half a cell
/// in both directions.
///
/// With Fire and Scintillation in `wanted` the four turned views of the rock are shifted too.
#[must_use]
pub fn trace_pose_set_shifted(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    pose: (f32, f32),
    grid: u16,
    wanted: MetricsWanted,
) -> PoseTrace {
    if let Some(status) = refusal(pose, grid) {
        return PoseTrace::refused(wanted, status);
    }
    PreparedEval::new_finished(stone, material).map_or_else(
        || PoseTrace::refused(wanted, NO_GEOMETRY),
        |eval| shifted_prepared(eval.stone(), &eval, pose, grid, wanted),
    )
}

/// [`trace_pose_set_shifted`] with the preparation the caller holds, past its refusals.
fn shifted_prepared(
    stone: StoneArena<'_>,
    eval: &PreparedEval<'_>,
    (yaw, pitch): (f32, f32),
    grid: u16,
    wanted: MetricsWanted,
) -> PoseTrace {
    let traced = shifted_views(stone, eval, (yaw, pitch), grid, wanted)
        .map(Box::new)
        .map_err(status_of);
    PoseTrace { wanted, traced }
}

/// The shifted view and, where `wanted` asks for it, its shifted rock.
fn shifted_views(
    stone: StoneArena<'_>,
    eval: &PreparedEval<'_>,
    (yaw, pitch): (f32, f32),
    grid: u16,
    wanted: MetricsWanted,
) -> Result<TracedPose, PoseTraceError> {
    if !wanted.fire_and_scintillation {
        let ledger = trace_pose_shifted(eval, yaw, pitch, grid, THREADS)?;
        return Ok(TracedPose { ledger, rock: None });
    }
    let frame = PoseFrame::of(yaw, pitch);
    let (ledger, turns): (Ledger, RockTurns) =
        trace_rock_stack_shifted(eval, frame, ROCK_DEG, grid, THREADS)?;
    let spreads = leaf_spreads(stone, eval, &ledger);
    Ok(TracedPose {
        ledger,
        rock: Some((turns, spreads)),
    })
}

/// The figures of many views of one stone under one sky and head, in the order of `poses`,
/// without Fire and Scintillation, on the threads of a tilt sweep.
///
/// With `shifted` the views are those of the shifted grid. Each entry is what
/// [`sum_pose_figures`] gives for the trace of its pose, bit for bit.
#[must_use]
pub fn evaluate_pose_list(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    poses: &[(f32, f32)],
    grid: u16,
    shifted: bool,
    (sky, head): (&Sky, Head),
) -> Vec<ObservedOpticalMetrics> {
    read_pose_list(stone, material, poses, grid, shifted, |trace| sum_pose_figures(trace, sky, head))
}

/// The same unshifted sweep with mask and class count evidence from each kept trace.
#[cfg(feature = "figure-cell-probe")]
#[must_use]
pub fn evaluate_pose_list_with_probe(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    poses: &[(f32, f32)],
    grid: u16,
    (sky, head): (&Sky, Head),
) -> Vec<(ObservedOpticalMetrics, Option<super::cell_probe::FigurePoseProbe>)> {
    read_pose_list(stone, material, poses, grid, false, |trace| {
        (sum_pose_figures(trace, sky, head), trace.figure_probe(sky, head))
    })
}

fn read_pose_list<T: Send>(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    poses: &[(f32, f32)],
    grid: u16,
    shifted: bool,
    read: impl Fn(&PoseTrace) -> T + Sync,
) -> Vec<T> {
    let wanted = MetricsWanted::CONSUMED_ONLY;
    let Some(eval) = PreparedEval::new_finished(stone, material) else {
        let trace = PoseTrace::refused(wanted, NO_GEOMETRY);
        return poses
            .iter()
            .map(|_| read(&trace))
            .collect();
    };
    let threads = resolve_threads(None).clamp(1, poses.len().max(1));
    let mut figures = Vec::with_capacity(poses.len());
    run_interleaved(
        poses.len(),
        threads,
        // No worker waits: every result of its share fits.
        poses.len().div_ceil(threads),
        &|job| {
            let pose = poses[job];
            let trace = match refusal(pose, grid) {
                Some(status) => PoseTrace::refused(wanted, status),
                None if shifted => shifted_prepared(eval.stone(), &eval, pose, grid, wanted),
                None => trace_pose_set_prepared(eval.stone(), &eval, pose, grid, wanted),
            };
            read(&trace)
        },
        &mut |_, observed| figures.push(observed),
    );
    figures
}

#[cfg(test)]
mod tests;
