//! Tracing one pose: every cell of the sampling square through the chain, handed to a sink.
//!
//! A pose has two frames. The cells lie on the plane of the central pose, and every ray runs
//! along the view direction of the pose that is traced; in [`trace_pose`] the two are the same.
//! The rows of the square are split statically over the workers and reach the sink from the
//! calling thread in row order, so the result does not depend on the number of threads.
//!
//! A pose can be traced under a cancel hook ([`trace_pose_ledger_cancellable`], and
//! [`trace_square_cancellable`] for a pose of a stack): the workers ask it before every row
//! and every [`CANCEL_STRIDE`] cells within one, and once it has answered `true` no further
//! cell is traced or handed out.

use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    super::{
        pattern::MAX_PATTERN_GRID,
        pose_batch::{resolve_threads, run_interleaved},
        prepared::PreparedEval,
    },
    chain::{CellBuffers, CellOutcome, trace_cell},
    frame::{CellSquare, PoseFrame, anchored_cell_ray, silhouette_half_extent},
    record::{Leaf, LeafPaths, Ledger, LedgerSink},
};

#[cfg(test)]
mod probe;
#[cfg(test)]
pub(in crate::color::metrics) use probe::{PosePhase, PoseProbe, poses_on_this_thread};

/// Finished rows a worker may hold back for the calling thread, besides the one it traces.
const ROWS_AHEAD: usize = 1;

/// A worker asks the cancel hook before every this many cells of a row, the first included.
const CANCEL_STRIDE: u16 = 64;

/// The cancel hook of a pose. Its `true` is kept, so it is not asked again.
struct Stop<'h> {
    cancelled: &'h (dyn Fn() -> bool + Sync),
    stopped: AtomicBool,
}

impl Stop<'_> {
    /// Whether the pose is to stop: asks the hook unless it has said so before.
    fn poll(&self) -> bool {
        if self.has_stopped() {
            return true;
        }
        let stop = (self.cancelled)();
        if stop {
            self.stopped.store(true, Ordering::Relaxed);
        }
        stop
    }

    fn has_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }
}

/// Why a pose is not traced. The sink has not been asked or handed anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::color::metrics) enum PoseTraceError {
    /// The grid is outside [`1..=MAX_PATTERN_GRID`](MAX_PATTERN_GRID).
    Grid(u16),
    /// The outline of the stone holds no solid, so there is nothing to trace.
    NoSolid,
}

impl std::fmt::Display for PoseTraceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Grid(grid) => write!(
                f,
                "a grid of {grid} cells is outside 1 to {MAX_PATTERN_GRID}"
            ),
            Self::NoSolid => f.write_str("the planes of the stone close no solid"),
        }
    }
}

impl std::error::Error for PoseTraceError {}

/// Traces the view of the stone of `eval` at `yaw` and `pitch` (radians) on a `grid` x `grid`
/// square, on at most `threads` workers (`None`: the machine's parallelism).
///
/// `sink` is called once per cell, in row order, from the calling thread.
pub(in crate::color::metrics) fn trace_pose(
    eval: &PreparedEval<'_>,
    yaw: f32,
    pitch: f32,
    grid: u16,
    threads: Option<usize>,
    sink: &mut impl LedgerSink,
) -> Result<(), PoseTraceError> {
    let frame = PoseFrame::of(yaw, pitch);
    let half = silhouette_half_extent(eval.outline(), frame);
    trace_pose_anchored(eval, frame, frame, grid, half, threads, sink)
}

/// [`trace_pose`] for one pose of a stack: the cells are those of the `center` pose, whose
/// square has the half side `half`, and the rays run along the view direction of `pose`.
///
/// With `pose` equal to `center` and `half` the half side of its view this is [`trace_pose`],
/// bit for bit.
pub(in crate::color::metrics) fn trace_pose_anchored(
    eval: &PreparedEval<'_>,
    center: PoseFrame,
    pose: PoseFrame,
    grid: u16,
    half: f32,
    threads: Option<usize>,
    sink: &mut impl LedgerSink,
) -> Result<(), PoseTraceError> {
    let square = CellSquare {
        center,
        grid,
        half,
        half_cell_shift: false,
    };
    trace_square(eval, square, pose, threads, sink)
}

/// The worker loop of every pose: traces the cells of `square` along the view direction of
/// `pose`. The square carries the phase of the grid, so it reaches every row alike.
pub(super) fn trace_square(
    eval: &PreparedEval<'_>,
    square: CellSquare,
    pose: PoseFrame,
    threads: Option<usize>,
    sink: &mut impl LedgerSink,
) -> Result<(), PoseTraceError> {
    run_square(eval, square, pose, threads, None, sink)
}

/// [`trace_square`] that stops when `stop` says so; the sink has then been handed only some of
/// the cells, in row order.
fn run_square(
    eval: &PreparedEval<'_>,
    square: CellSquare,
    pose: PoseFrame,
    threads: Option<usize>,
    stop: Option<&Stop<'_>>,
    sink: &mut impl LedgerSink,
) -> Result<(), PoseTraceError> {
    let grid = square.grid;
    // The grids `anchored_cell_ray` has no ray for are refused here, for the whole pose.
    if !(1..=MAX_PATTERN_GRID).contains(&grid) {
        return Err(PoseTraceError::Grid(grid));
    }
    if !eval.outline().has_solid() {
        return Err(PoseTraceError::NoSolid);
    }
    #[cfg(test)]
    eval.pose_probe().request(pose);
    let request = PoseRequest {
        eval,
        square,
        pose,
        radius: eval.outline().radius(),
        wants_paths: sink.wants_paths(),
        stop,
    };
    run_interleaved(
        usize::from(grid),
        resolve_threads(threads),
        ROWS_AHEAD,
        &|row| request.trace_row(row),
        // A row may be cut short once the pose has stopped, so none is handed out from then on.
        &mut |row, traced| {
            if !stop.is_some_and(Stop::has_stopped) {
                request.deliver(row, &traced, sink);
            }
        },
    );
    Ok(())
}

/// The kept ledger of the view at `yaw` and `pitch`, with side records when `keeps_paths`:
/// its half side, radius and eye direction are those the pose was traced with.
pub(in crate::color::metrics) fn trace_pose_ledger(
    eval: &PreparedEval<'_>,
    yaw: f32,
    pitch: f32,
    grid: u16,
    threads: Option<usize>,
    keeps_paths: bool,
) -> Result<Ledger, PoseTraceError> {
    let frame = PoseFrame::of(yaw, pitch);
    let half = silhouette_half_extent(eval.outline(), frame);
    trace_anchored_ledger(eval, frame, frame, grid, half, threads, keeps_paths)
}

/// [`trace_pose_ledger`] under the cancel hook `cancelled`, which the workers call; `None`
/// when it answered `true` while the pose was traced.
pub(in crate::color::metrics) fn trace_pose_ledger_cancellable(
    eval: &PreparedEval<'_>,
    (yaw, pitch): (f32, f32),
    grid: u16,
    half_cell_shift: bool,
    threads: Option<usize>,
    keeps_paths: bool,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<Option<Ledger>, PoseTraceError> {
    let frame = PoseFrame::of(yaw, pitch);
    let square = CellSquare {
        center: frame,
        grid,
        half: silhouette_half_extent(eval.outline(), frame),
        half_cell_shift,
    };
    square_ledger_cancellable(eval, square, frame, threads, keeps_paths, cancelled)
}

/// Keeps a completed square on its original anchor, including when its eye is turned.
pub(super) fn square_ledger_cancellable(
    eval: &PreparedEval<'_>,
    square: CellSquare,
    pose: PoseFrame,
    threads: Option<usize>,
    keeps_paths: bool,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<Option<Ledger>, PoseTraceError> {
    let mut ledger = empty_ledger(eval, square, pose, keeps_paths);
    let complete = trace_square_cancellable(eval, square, pose, threads, cancelled, &mut ledger)?;
    Ok(complete.then_some(ledger))
}

/// [`trace_square`] under the cancel hook `cancelled`, which the workers call; `false` when
/// it answered `true` while the pose was traced, and `sink` then holds only some cells.
pub(in crate::color::metrics) fn trace_square_cancellable(
    eval: &PreparedEval<'_>,
    square: CellSquare,
    pose: PoseFrame,
    threads: Option<usize>,
    cancelled: &(dyn Fn() -> bool + Sync),
    sink: &mut impl LedgerSink,
) -> Result<bool, PoseTraceError> {
    let stop = Stop {
        cancelled,
        stopped: AtomicBool::new(false),
    };
    run_square(eval, square, pose, threads, Some(&stop), sink)?;
    Ok(!stop.has_stopped())
}

/// The kept ledger of [`trace_pose_anchored`]; its eye direction is that of `pose`.
pub(in crate::color::metrics) fn trace_anchored_ledger(
    eval: &PreparedEval<'_>,
    center: PoseFrame,
    pose: PoseFrame,
    grid: u16,
    half: f32,
    threads: Option<usize>,
    keeps_paths: bool,
) -> Result<Ledger, PoseTraceError> {
    let square = CellSquare {
        center,
        grid,
        half,
        half_cell_shift: false,
    };
    square_ledger(eval, square, pose, threads, keeps_paths)
}

/// The kept ledger of [`trace_square`].
pub(super) fn square_ledger(
    eval: &PreparedEval<'_>,
    square: CellSquare,
    pose: PoseFrame,
    threads: Option<usize>,
    keeps_paths: bool,
) -> Result<Ledger, PoseTraceError> {
    let mut ledger = empty_ledger(eval, square, pose, keeps_paths);
    trace_square(eval, square, pose, threads, &mut ledger)?;
    Ok(ledger)
}

/// The ledger of `square` seen along `pose`, before its first cell.
fn empty_ledger(
    eval: &PreparedEval<'_>,
    square: CellSquare,
    pose: PoseFrame,
    keeps_paths: bool,
) -> Ledger {
    let ledger = Ledger::new(square, pose, eval.outline().radius());
    if keeps_paths {
        ledger.with_paths()
    } else {
        ledger
    }
}

/// What every worker of one pose reads.
struct PoseRequest<'r, 'a> {
    eval: &'r PreparedEval<'a>,
    square: CellSquare,
    pose: PoseFrame,
    radius: f32,
    wants_paths: bool,
    stop: Option<&'r Stop<'r>>,
}

/// Where one cell of a traced row ends in the row's lists, and how its chain ended.
struct RowCell {
    /// `None` for a ray that misses the stone.
    unresolved: Option<f32>,
    leaves_end: usize,
    paths_end: usize,
    facets_end: usize,
}

/// One traced row: its cells in column order, and their lists one after the other.
struct RowTrace {
    cells: Vec<RowCell>,
    leaves: Vec<Leaf>,
    paths: Vec<LeafPaths>,
    facets: Vec<u16>,
}

impl PoseRequest<'_, '_> {
    fn trace_row(&self, row: usize) -> RowTrace {
        // A row is below the grid, which is a `u16`.
        let j = u16::try_from(row).expect("a row of the grid");
        let mut buffers = CellBuffers::new(self.wants_paths);
        let mut traced = RowTrace {
            cells: Vec::with_capacity(usize::from(self.square.grid)),
            leaves: Vec::new(),
            paths: Vec::new(),
            facets: Vec::new(),
        };
        for i in 0..self.square.grid {
            if i.is_multiple_of(CANCEL_STRIDE) && self.stop.is_some_and(Stop::poll) {
                break;
            }
            let ray = anchored_cell_ray(self.square, self.radius, i, j, self.pose.forward)
                .expect("the grid was checked and the cell lies in it");
            #[cfg(test)]
            self.eval
                .pose_probe()
                .cell(self.pose, j, i, PosePhase::Traced);
            let unresolved = match trace_cell(self.eval, ray, &mut buffers) {
                CellOutcome::Miss => None,
                CellOutcome::Traced { unresolved } => Some(unresolved),
            };
            traced.leaves.extend_from_slice(&buffers.leaves);
            traced.paths.extend_from_slice(&buffers.paths);
            traced.facets.extend_from_slice(&buffers.facets);
            traced.cells.push(RowCell {
                unresolved,
                leaves_end: traced.leaves.len(),
                paths_end: traced.paths.len(),
                facets_end: traced.facets.len(),
            });
        }
        traced
    }

    /// Hands the cells of row `row` to `sink`, in column order.
    fn deliver(&self, row: usize, traced: &RowTrace, sink: &mut impl LedgerSink) {
        let j = u16::try_from(row).expect("a row of the grid");
        let (mut leaves, mut paths, mut facets) = (0, 0, 0);
        for (i, cell) in (0..self.square.grid).zip(&traced.cells) {
            #[cfg(test)]
            self.eval
                .pose_probe()
                .cell(self.pose, j, i, PosePhase::Delivered);
            match cell.unresolved {
                Some(unresolved) => sink.cell(
                    i,
                    j,
                    &traced.leaves[leaves..cell.leaves_end],
                    &traced.paths[paths..cell.paths_end],
                    &traced.facets[facets..cell.facets_end],
                    unresolved,
                ),
                None => sink.miss(i, j),
            }
            (leaves, paths, facets) = (cell.leaves_end, cell.paths_end, cell.facets_end);
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
