//! The hidden command that collects calibration data over a design library.

use std::path::PathBuf;

/// `calibrate-precision`: every figure of a design library's stones on both grids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalibratePrecisionArgs {
    /// The design library, opened read-only.
    pub library: PathBuf,
    /// Where the comparisons are written; a file that does not exist.
    pub out: PathBuf,
    /// Measure only this many designs, the first by id (`--limit`), for a trial run.
    pub limit: Option<usize>,
}
