//! Catalogue-wide scalar facts a search UI's filter controls need: the total design
//! count, the distinct shape/gear vocabularies, and the *usable* min/max bounds for
//! each range-filterable attribute.

use super::super::Database;
use crate::model::filter::AttributeRanges;
use anyhow::{Context, Result};
use tracing::warn;

/// The percentile used as the range-filter sliders' *usable* upper bound (see
/// `Database::get_attribute_ranges`). All four range-filterable attributes share the
/// same long-right-tail shape in the real catalogue, so one percentile applies
/// uniformly.
const RANGE_BOUND_PERCENTILE: f64 = 99.0;

/// A raw maximum more than this many times the derived bound is logged as a probable
/// data-entry error (see `warn_if_outlier`). Genuine long tails stay under about 3x the
/// p99 bound; a confirmed data error was about 200x.
const OUTLIER_WARNING_RATIO: f64 = 5.0;

impl Database {
    /// Returns the total number of diagram entries stored.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `COUNT` query fails (e.g. a broken or
    /// inaccessible database). This allows a broken database to be distinguished
    /// from a genuinely empty one.
    pub fn get_total_count(&self) -> Result<usize> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM diagram_entries", [], |r| r.get(0))
            .context("Failed to count diagram_entries")?;
        // A SQL COUNT(*) is never negative, so the fallback is unreachable.
        Ok(usize::try_from(count).unwrap_or_default())
    }

    /// Returns the union of the seeded `shape_vocabulary` (see `DEFAULT_SHAPES`) and
    /// every distinct non-empty `shape` value actually present in `diagram_details`,
    /// deduplicated, alphabetically sorted across the union (not canonical-list-first)
    /// so scraped shapes don't leave an arbitrary subset of the dropdown out of order.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running the underlying `SELECT` query fails. A
    /// row whose value fails to decode as a `String` is silently skipped.
    pub fn get_unique_shapes(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT name FROM (
                 SELECT name FROM shape_vocabulary
                 UNION
                 SELECT shape AS name FROM diagram_details WHERE shape IS NOT NULL AND shape != ''
             ) ORDER BY name ASC",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        let mut shapes = Vec::new();
        for s in rows.flatten() {
            shapes.push(s);
        }
        Ok(shapes)
    }

    /// Returns every distinct non-empty `index_gear` value across all diagram details,
    /// numerically sorted. `index_gear` is stored as INTEGER (see
    /// `migrate_numeric_columns`) and cast back to TEXT, since every caller treats gear
    /// as a display/dropdown string, not a number.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running the underlying `SELECT DISTINCT` query
    /// fails. A row whose value fails to decode as a `String` is silently skipped.
    pub fn get_unique_gears(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT CAST(index_gear AS TEXT) FROM diagram_details WHERE index_gear IS NOT NULL ORDER BY index_gear ASC",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        let mut gears = Vec::new();
        for g in rows.flatten() {
            gears.push(g);
        }
        Ok(gears)
    }

    /// Returns *usable* min/max bounds across the catalogue for each range-filterable
    /// attribute (refractive index, L/W ratio, volume, facet count) -- the scale the
    /// range-filter sliders are sized against.
    ///
    /// The lower bound is the real minimum. The upper bound is
    /// [`RANGE_BOUND_PERCENTILE`], not the raw maximum: real scraped data has
    /// occasional single-row data-entry errors (e.g. a `volume` of `195` when `vol/w³`
    /// cannot physically exceed ~1.8) that would otherwise compress 99%+ of the
    /// catalogue into a sliver of the slider's travel. A raw maximum far beyond the
    /// percentile bound is only logged, never altered or dropped.
    ///
    /// Returns `(0.0, 0.0)` / `(0, 0)` for an attribute with no non-null values.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running the one scan of `diagram_details` fails.
    /// A value that fails to decode as a number (a legacy TEXT entry in a numeric
    /// column) is silently skipped.
    pub fn get_attribute_ranges(&self) -> Result<AttributeRanges> {
        // One scan of the four columns; the sorting is done here, once per column.
        let mut stmt = self.conn.prepare_cached(
            "SELECT refractive_index, lw_ratio, volume, facets FROM diagram_details",
        )?;
        let mut ri = Vec::new();
        let mut lw_ratio = Vec::new();
        let mut volume = Vec::new();
        let mut facets = Vec::new();
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            ri.extend(row.get::<_, f64>(0).ok());
            lw_ratio.extend(row.get::<_, f64>(1).ok());
            volume.extend(row.get::<_, f64>(2).ok());
            facets.extend(row.get::<_, i64>(3).ok());
        }
        Ok(AttributeRanges {
            ri: attribute_bounds_f64("refractive_index", ri),
            lw_ratio: attribute_bounds_f64("lw_ratio", lw_ratio),
            volume: attribute_bounds_f64("volume", volume),
            facets: attribute_bounds_i64("facets", facets),
        })
    }
}

/// `(min, usable_max)` for a `REAL` attribute column from its non-null `values`, in any
/// order -- see [`Database::get_attribute_ranges`]'s doc comment for what "usable" means.
/// Logs a warning (does not error, and touches no data) when the raw maximum sits far
/// beyond the derived bound, since that gap is the signature of a data-entry error
/// rather than a legitimately wide distribution.
fn attribute_bounds_f64(column: &str, mut values: Vec<f64>) -> (f64, f64) {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let (Some(&min), Some(&raw_max)) = (values.first(), values.last()) else {
        return (0.0, 0.0);
    };
    let bound_max = percentile_of_sorted(&values, RANGE_BOUND_PERCENTILE).max(min);

    warn_if_outlier(column, raw_max, bound_max);
    (min, bound_max)
}

/// Integer counterpart of [`attribute_bounds_f64`], for `facets` (`INTEGER`).
/// The percentile is computed in `f64` (the same interpolated method as the REAL
/// columns) and rounded up, so the bound never sits inside a facet count no design
/// actually has.
fn attribute_bounds_i64(column: &str, mut values: Vec<i64>) -> (i64, i64) {
    values.sort_unstable();
    let (Some(&min), Some(&raw_max)) = (values.first(), values.last()) else {
        return (0, 0);
    };
    let floats: Vec<f64> = values.iter().map(|&v| v as f64).collect();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a percentile of the stored i64 values lies between the smallest and the largest of them, so it fits i64"
    )]
    let bound_max = (percentile_of_sorted(&floats, RANGE_BOUND_PERCENTILE).ceil() as i64).max(min);

    warn_if_outlier(column, raw_max as f64, bound_max as f64);
    (min, bound_max)
}

/// Linear-interpolation percentile (the same "linear" method `numpy.percentile`
/// defaults to): walks to fractional index `p/100 * (n-1)` in the sorted slice and
/// interpolates between the two bracketing values. `values` must be sorted ascending
/// and non-empty (callers only reach this after checking `.first()`).
pub(in crate::db::sqlite) fn percentile_of_sorted(values: &[f64], p: f64) -> f64 {
    let n = values.len();
    if n == 1 {
        return values[0];
    }
    let idx = (p / 100.0) * (n - 1) as f64;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "idx lies in 0..=n-1 for a percentile in 0..=100, so the floor is a valid index"
    )]
    let lo = idx.floor() as usize;
    let hi = (lo + 1).min(n - 1);
    let frac = idx - lo as f64;
    frac.mul_add(values[hi] - values[lo], values[lo])
}

/// Logs a warning when `raw_max` sits more than [`OUTLIER_WARNING_RATIO`] times beyond
/// `bound` -- the signature of a data-entry error, not a legitimately wide
/// distribution. Purely observational: never errors, never touches any row.
fn warn_if_outlier(column: &str, raw_max: f64, bound: f64) {
    if bound > 0.0 && raw_max > bound * OUTLIER_WARNING_RATIO {
        warn!(
            "diagram_details.{column}: raw max {raw_max} is {:.0}x its p{RANGE_BOUND_PERCENTILE} \
             range-filter bound of {bound} -- likely a data-entry error in the source catalog, \
             not a real outlier. The row is left untouched and still matches searches while that \
             slider side is unfiltered; it just no longer sets the slider's scale.",
            raw_max / bound
        );
    }
}
