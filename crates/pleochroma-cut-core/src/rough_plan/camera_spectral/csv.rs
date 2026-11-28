//! Tolerant CSV reading and resampling onto the fixed grid.

use super::{GRID_LEN, GRID_STEP_NM, SpectralError, grid_wavelength_nm};

/// Values below this are rejected; values in `[-NEGATIVE_LIMIT, 0)` are clamped to 0.
pub(super) const NEGATIVE_LIMIT: f64 = 1e-3;

/// What a resampled curve holds outside the wavelength range of its source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outside {
    /// Zero: no sensitivity or no power where nothing was measured.
    Zero,
    /// The value at the nearest end of the source: a transmission measured from 400 to 700 nm
    /// is not opaque outside that range.
    Hold,
}

/// The fields of one data line.
///
/// A line with a semicolon or a tab is split on those only, and a comma inside a field is a
/// decimal comma (`12,5` is 12.5). Any other line is split on commas and white space. Empty
/// fields of the second kind are dropped; of the first kind only trailing ones are.
fn split_fields(line: &str) -> Vec<String> {
    if line.contains([';', '\t']) {
        let mut fields: Vec<String> = line
            .split([';', '\t'])
            .map(|field| field.trim().replace(',', "."))
            .collect();
        while fields.last().is_some_and(String::is_empty) {
            fields.pop();
        }
        fields
    } else {
        line.split(|c: char| c == ',' || c.is_whitespace())
            .filter(|field| !field.is_empty())
            .map(str::to_owned)
            .collect()
    }
}

/// Whether a line that is not a data row may be a header: a line starting with a number is a
/// damaged data row, not a header.
fn may_be_header(line: &str) -> bool {
    !line.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '.'))
}

/// Parse the `columns` numeric fields of every data row.
///
/// Delimiters: a semicolon or a tab (then a comma is a decimal comma), else comma and white
/// space. Blank lines and lines starting with `#` are skipped, and so is a byte order mark at the
/// start. A first line that is not numeric and does not start like a number (before any data row)
/// is taken as a header. Every other line must hold exactly `columns` finite numbers, else it is
/// an error.
pub(super) fn parse_table(text: &str, columns: usize) -> Result<Vec<Vec<f64>>, SpectralError> {
    let mut rows: Vec<Vec<f64>> = Vec::new();
    let mut header_skipped = false;
    for (line_index, raw) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields = split_fields(line);
        let parsed: Option<Vec<f64>> = if fields.len() == columns {
            fields
                .iter()
                .map(|field| field.parse::<f64>().ok().filter(|v| v.is_finite()))
                .collect()
        } else {
            None
        };
        match parsed {
            Some(values) => rows.push(values),
            None if rows.is_empty() && !header_skipped && may_be_header(line) => {
                header_skipped = true;
            }
            None => {
                return Err(SpectralError::Parse {
                    line: line_index + 1,
                    message: format!("expected {columns} finite numbers"),
                });
            }
        }
    }
    if rows.len() < 2 {
        return Err(SpectralError::TooFewRows { found: rows.len() });
    }
    Ok(rows)
}

/// The mean over `[a, b]` of the piecewise-linear curve through `(wavelengths, values)`, held at
/// its end values or zero outside the source range.
fn cell_mean(wavelengths: &[f64], values: &[f64], a: f64, b: f64, outside: Outside) -> f64 {
    let (first, last) = (wavelengths[0], wavelengths[wavelengths.len() - 1]);
    let mut integral = 0.0;
    // The part of the cell below and above the source range.
    if outside == Outside::Hold {
        integral = values[0].mul_add((b.min(first) - a).max(0.0), integral);
        integral = values[values.len() - 1].mul_add((b - a.max(last)).max(0.0), integral);
    }
    for (pair, value) in wavelengths.windows(2).zip(values.windows(2)) {
        let (lo, hi) = (a.max(pair[0]), b.min(pair[1]));
        if hi <= lo {
            continue;
        }
        let slope = (value[1] - value[0]) / (pair[1] - pair[0]);
        let at = |x: f64| slope.mul_add(x - pair[0], value[0]);
        integral = f64::mul_add(f64::midpoint(at(lo), at(hi)), hi - lo, integral);
    }
    integral / (b - a)
}

/// Resample `values(wavelengths)` linearly onto the grid; zero outside the source range.
///
/// See [`resample_to_grid_with`].
pub(super) fn resample_to_grid(
    wavelengths: &[f64],
    values: &[f64],
) -> Result<[f64; GRID_LEN], SpectralError> {
    resample_to_grid_with(wavelengths, values, Outside::Zero)
}

/// Resample `values(wavelengths)` linearly onto the grid.
///
/// Wavelengths must increase strictly; values below -1e-3 are rejected, tiny negatives are
/// clamped to 0. Grid points outside the source range get 0 or the end value, as `outside` says.
/// A source with a point spacing finer than the grid's is averaged over the grid cell
/// (grid point plus and minus half a step) instead of sampled at the grid point, so narrow lines
/// are not kept or lost by their position.
pub(super) fn resample_to_grid_with(
    wavelengths: &[f64],
    values: &[f64],
    outside: Outside,
) -> Result<[f64; GRID_LEN], SpectralError> {
    if wavelengths.len() != values.len() || wavelengths.len() < 2 {
        return Err(SpectralError::TooFewRows {
            found: wavelengths.len().min(values.len()),
        });
    }
    for (index, pair) in wavelengths.windows(2).enumerate() {
        if pair[1].partial_cmp(&pair[0]) != Some(core::cmp::Ordering::Greater) {
            return Err(SpectralError::NotMonotone { index: index + 1 });
        }
    }
    let mut clean = Vec::with_capacity(values.len());
    for (index, &value) in values.iter().enumerate() {
        if !value.is_finite() {
            return Err(SpectralError::InvalidInput(format!(
                "non-finite value in row {index}"
            )));
        }
        if value < -NEGATIVE_LIMIT {
            return Err(SpectralError::NegativeValue { index, value });
        }
        clean.push(value.max(0.0));
    }
    let first = wavelengths[0];
    let last = wavelengths[wavelengths.len() - 1];
    if last < grid_wavelength_nm(0) || first > grid_wavelength_nm(GRID_LEN - 1) {
        return Err(SpectralError::NoOverlap);
    }
    let fine = wavelengths.windows(2).any(|w| w[1] - w[0] < GRID_STEP_NM);
    let mut out = [0.0; GRID_LEN];
    for (i, slot) in out.iter_mut().enumerate() {
        let lambda = grid_wavelength_nm(i);
        if fine {
            let half = GRID_STEP_NM / 2.0;
            *slot = cell_mean(wavelengths, &clean, lambda - half, lambda + half, outside);
            continue;
        }
        if lambda < first {
            if outside == Outside::Hold {
                *slot = clean[0];
            }
            continue;
        }
        if lambda > last {
            if outside == Outside::Hold {
                *slot = clean[clean.len() - 1];
            }
            continue;
        }
        let upper = wavelengths.partition_point(|&w| w <= lambda);
        if upper >= wavelengths.len() {
            *slot = clean[clean.len() - 1];
        } else {
            let lo = upper - 1;
            let t = (lambda - wavelengths[lo]) / (wavelengths[upper] - wavelengths[lo]);
            *slot = (clean[upper] - clean[lo]).mul_add(t, clean[lo]);
        }
    }
    Ok(out)
}

/// Read a two-column `wavelength, value` table onto the grid (zero outside the file's range).
pub(super) fn read_curve(text: &str) -> Result<[f64; GRID_LEN], SpectralError> {
    read_curve_with(text, Outside::Zero).map(|(curve, _)| curve)
}

/// Read a two-column `wavelength, value` table onto the grid. The second value is the
/// wavelength range `[first, last]` of the file when it does not cover the whole grid, `None`
/// when it does.
pub(super) fn read_curve_with(
    text: &str,
    outside: Outside,
) -> Result<([f64; GRID_LEN], Option<[f64; 2]>), SpectralError> {
    let rows = parse_table(text, 2)?;
    let wavelengths: Vec<f64> = rows.iter().map(|row| row[0]).collect();
    let values: Vec<f64> = rows.iter().map(|row| row[1]).collect();
    let curve = resample_to_grid_with(&wavelengths, &values, outside)?;
    let range = [wavelengths[0], wavelengths[wavelengths.len() - 1]];
    let covers = range[0] <= grid_wavelength_nm(0) && range[1] >= grid_wavelength_nm(GRID_LEN - 1);
    Ok((curve, (!covers).then_some(range)))
}
