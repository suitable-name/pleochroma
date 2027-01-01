//! Validation of the sampling: the same poses on the grid shifted by half a cell in both
//! directions, so that the difference of a figure between the two grids can be read off.
//!
//! No shown figure is traced here. The shift reaches the one cell function of the crate through
//! [`CellSquare::half_cell_shift`], and the cells run through the worker loop of every pose.

use super::{
    super::prepared::PreparedEval,
    frame::{CellSquare, PoseFrame, silhouette_half_extent},
    pose::{PoseTraceError, square_ledger},
    record::Ledger,
};

/// The shifted square of the view or stack whose central pose is `center`; its half side is
/// that of the unshifted square.
fn shifted_square(eval: &PreparedEval<'_>, center: PoseFrame, grid: u16) -> CellSquare {
    CellSquare {
        center,
        grid,
        half: silhouette_half_extent(eval.outline(), center),
        half_cell_shift: true,
    }
}

/// The kept ledger of one view on the shifted grid, without side records.
pub(in crate::color::metrics) fn trace_pose_shifted(
    eval: &PreparedEval<'_>,
    yaw: f32,
    pitch: f32,
    grid: u16,
    threads: Option<usize>,
) -> Result<Ledger, PoseTraceError> {
    let frame = PoseFrame::of(yaw, pitch);
    let square = shifted_square(eval, frame, grid);
    square_ledger(eval, square, frame, threads, false)
}

/// The ledgers of an anchored stack on the shifted grid: the `center` pose first, then the four
/// `turns` in their order.
///
/// All five poses trace one square, so a stack cannot mix the two grids.
pub(in crate::color::metrics) fn trace_stack_shifted(
    eval: &PreparedEval<'_>,
    center: PoseFrame,
    turns: &[PoseFrame; 4],
    grid: u16,
    threads: Option<usize>,
    keeps_paths: bool,
) -> Result<[Ledger; 5], PoseTraceError> {
    let square = shifted_square(eval, center, grid);
    let trace = |pose| square_ledger(eval, square, pose, threads, keeps_paths);
    let [first, second, third, fourth] = *turns;
    Ok([
        trace(center)?,
        trace(first)?,
        trace(second)?,
        trace(third)?,
        trace(fourth)?,
    ])
}

#[cfg(test)]
mod tests;
