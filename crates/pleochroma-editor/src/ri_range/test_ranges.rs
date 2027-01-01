//! Made-up ranges for the tests of this crate and of the programs that show a range.

use super::{RiGridRow, RiRange, THRESHOLD_VERSION};

/// A row at index `n` whose figures are all zero.
#[must_use]
pub const fn row(n: f64) -> RiGridRow {
    RiGridRow {
        n,
        windowing_table_up: 0.0,
        windowing_tilt: 0.0,
        brilliance_tilt: 0.0,
        extinction_tilt: 0.0,
    }
}

/// A range of a design with index `n0`, with one row and the given bounds.
#[must_use]
pub fn range(n0: f64, n_low: Option<f64>, n_high: Option<f64>) -> RiRange {
    let own = row(n0);
    RiRange {
        n0,
        own,
        rows: vec![own],
        n_low,
        n_high,
        threshold_version: THRESHOLD_VERSION,
    }
}
