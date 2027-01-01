//! Tier 2: camera sensitivity from reference filters photographed in the rig.
//!
//! # Model
//!
//! The corrected rig image of filter `k` gives a mean transmittance `t_kc` per channel `c`,
//! relative to the empty backlit rig: `t_kc = sum_i w_i T_k(i) S_c(i) / sum_i w_i S_c(i)` with
//! `w_i` the trapezoid weight times the backlight SPD `E(i)` (see [`backlight_weights`]). The
//! scale of `S_c` is not identifiable from ratios, so it is fixed by `sum_i omega_i S_c(i) = 1`
//! with `omega = w / sum(w)`, which makes every equation linear:
//!
//! * filter row `k`: `sum_i omega_i T_k(i) S_c(i) = t_kc`
//! * white row:      `sum_i omega_i S_c(i) = 1`
//!
//! Per channel the fit is `min ||A s - b||^2 + lambda ||D s||^2 + eps ||s||^2` with `s >= 0`,
//! `D` the second difference, solved by an active-set NNLS on the normal equations. `lambda` is
//! shared by the three channels (they have the same `A`) and chosen by generalised
//! cross-validation of the unconstrained fit over [`LAMBDA_GRID_LEN`] fixed values. The white
//! row is one least-squares row, so the solution is rescaled afterwards to meet it exactly
//! (the ratios `fitted_k / fitted_white` that every use of the response forms do not change),
//! and the reported residuals are those of the ratios.

use super::{
    GRID_LEN, SpectralError,
    csv::{Outside, read_curve_with},
    linalg::{cholesky, cholesky_solve, condition_estimate, nnls_normal},
    response::{CameraResponse, ResponseTier, trapezoid_weight},
};

/// Smallest number of reference filters the calibration accepts.
pub const MIN_REFERENCE_FILTERS: usize = 6;
/// Smallest effective degrees of freedom the calibration accepts.
///
/// The degrees of freedom are the trace of the hat matrix at the chosen weight. Below it the filters constrain too few independent directions of the
/// response (for example six copies of one filter, which span two directions with the white row,
/// so their hat trace stays below 2) and the result would be the smoothness prior.
pub const MIN_EFFECTIVE_DOF: f64 = 2.5;
/// Number of candidate smoothness weights tried by generalised cross-validation.
pub const LAMBDA_GRID_LEN: usize = 12;
/// Exponent (base 10, relative to the mean diagonal of `A^T A`) of the first candidate weight;
/// the candidates are `10^(-8 + j)` for `j = 0..12`.
const LAMBDA_FIRST_EXPONENT: i32 = -8;
/// Tiny ridge (relative to the mean diagonal of `A^T A`) that keeps the system definite.
const RIDGE: f64 = 1e-10;
/// A candidate is skipped when `rows - trace(hat)` is below this fraction of `rows`
/// (the fit interpolates; the GCV ratio is numerically meaningless there).
const GCV_MIN_DOF_FRACTION: f64 = 1e-6;

/// A reference filter: transmission on the grid plus the measured mean transmittance RGB.
#[derive(Debug, Clone, PartialEq)]
pub struct ReferenceFilter {
    /// Free-text name (for reports).
    pub name: String,
    /// Spectral transmission on the 380 to 780 nm grid, in `[0, 1]`.
    pub transmission: [f64; GRID_LEN],
    /// Mean transmittance in the rig per camera channel (relative to the empty backlit rig).
    pub measured_rgb: [f64; 3],
}

impl ReferenceFilter {
    /// Build from gridded data.
    ///
    /// # Errors
    /// Transmission outside `[0, 1.05]` or any non-finite number.
    pub fn new(
        name: &str,
        transmission: [f64; GRID_LEN],
        measured_rgb: [f64; 3],
    ) -> Result<Self, SpectralError> {
        if transmission
            .iter()
            .any(|t| !t.is_finite() || *t < 0.0 || *t > 1.05)
        {
            return Err(SpectralError::InvalidInput(format!(
                "filter {name}: transmission must lie in [0, 1] (fractions, not percent)"
            )));
        }
        if measured_rgb.iter().any(|v| !v.is_finite()) {
            return Err(SpectralError::InvalidInput(format!(
                "filter {name}: measured RGB is not finite"
            )));
        }
        Ok(Self {
            name: name.to_owned(),
            transmission,
            measured_rgb,
        })
    }

    /// Build from a `wavelength_nm, transmission` CSV (any spacing, fractions in `[0, 1]`).
    ///
    /// Also reports the file's wavelength range `[first, last]` in nm when it does not cover
    /// the whole 380 to 780 nm grid (`None` when it does). Outside the wavelength range of the
    /// file the transmission holds its end values; that is an assumption the calibration
    /// cannot test.
    ///
    /// # Errors
    /// See [`SpectralError`].
    pub fn from_csv_checked(
        name: &str,
        transmission_csv: &str,
        measured_rgb: [f64; 3],
    ) -> Result<(Self, Option<[f64; 2]>), SpectralError> {
        let (curve, partial_range) = read_curve_with(transmission_csv, Outside::Hold)?;
        Ok((Self::new(name, curve, measured_rgb)?, partial_range))
    }
}

/// Quality numbers of a tier 2 calibration.
#[derive(Debug, Clone, PartialEq)]
pub struct CalibrationReport {
    /// Reference filters used.
    pub filter_count: usize,
    /// The candidate smoothness weights (absolute values).
    pub lambda_grid: [f64; LAMBDA_GRID_LEN],
    /// GCV score per candidate; `INFINITY` where the candidate was skipped.
    pub gcv: [f64; LAMBDA_GRID_LEN],
    /// Index of the chosen candidate.
    pub lambda_index: usize,
    /// The chosen smoothness weight.
    pub lambda: f64,
    /// Effective degrees of freedom (trace of the hat matrix) at the chosen weight, out of
    /// `filter_count + 1` data rows per channel.
    pub effective_dof: f64,
    /// RMS of the transmittance residual over all filters and channels (final, non-negative
    /// fit).
    pub residual_rms: f64,
    /// The same RMS per channel.
    pub channel_residual_rms: [f64; 3],
    /// Estimated condition number of the regularised normal matrix at the chosen weight
    /// (`lambda_max / lambda_min` by power and inverse iteration). Large means the filters
    /// constrain the response poorly; it includes the tiny ridge, so it is finite.
    pub condition_estimate: f64,
}

/// Quadrature weights `omega_i = q_i E_i / sum(q E)` of the backlight (`q` the trapezoid
/// weights), summing to 1.
///
/// Camera RGB of a transmitted spectrum relative to the backlight is
/// `sum omega T S / sum omega S`.
///
/// # Errors
/// Negative or non-finite SPD, or an all-zero SPD.
pub fn backlight_weights(backlight: &[f64; GRID_LEN]) -> Result<[f64; GRID_LEN], SpectralError> {
    if backlight.iter().any(|e| !e.is_finite() || *e < 0.0) {
        return Err(SpectralError::InvalidInput(
            "backlight SPD must be finite and non-negative".to_owned(),
        ));
    }
    let mut weights = [0.0; GRID_LEN];
    let mut total = 0.0;
    for i in 0..GRID_LEN {
        weights[i] = trapezoid_weight(i) * backlight[i];
        total += weights[i];
    }
    if total <= 0.0 {
        return Err(SpectralError::InvalidInput(
            "backlight SPD is zero everywhere".to_owned(),
        ));
    }
    for w in &mut weights {
        *w /= total;
    }
    Ok(weights)
}

/// The linear system of one calibration: the design matrix (one row per filter and the white
/// row), its normal matrix and the roughness matrix, all row-major.
struct System {
    /// Grid points (columns of the design matrix).
    size: usize,
    /// Data rows: the filters and the white row.
    rows: usize,
    /// The design matrix, `rows x size`.
    design: Vec<f64>,
    /// `A^T A`, `size x size`.
    ata: Vec<f64>,
    /// The roughness matrix `D^T D` of the second difference, `size x size`.
    dtd: Vec<f64>,
    /// The mean diagonal of `A^T A`.
    scale: f64,
}

impl System {
    /// The system of `filters` under the backlight weights `omega`.
    ///
    /// # Errors
    /// [`SpectralError::Singular`] when the normal matrix has no positive scale.
    fn new(filters: &[ReferenceFilter], omega: &[f64; GRID_LEN]) -> Result<Self, SpectralError> {
        let size = GRID_LEN;
        let rows = filters.len() + 1;
        let mut design = vec![0.0; rows * size];
        for (row, filter) in filters.iter().enumerate() {
            for col in 0..size {
                design[row * size + col] = omega[col] * filter.transmission[col];
            }
        }
        for col in 0..size {
            design[filters.len() * size + col] = omega[col];
        }
        // Normal matrix A^T A, roughness matrix D^T D.
        let mut ata = vec![0.0; size * size];
        for row in 0..rows {
            for col in 0..size {
                let entry = design[row * size + col];
                for other in 0..size {
                    ata[col * size + other] =
                        entry.mul_add(design[row * size + other], ata[col * size + other]);
                }
            }
        }
        let scale = (0..size).map(|col| ata[col * size + col]).sum::<f64>() / size as f64;
        if scale <= 0.0 || !scale.is_finite() {
            return Err(SpectralError::Singular);
        }
        let mut dtd = vec![0.0; size * size];
        for centre in 1..(size - 1) {
            let idx = [centre - 1, centre, centre + 1];
            let coef = [1.0, -2.0, 1.0];
            for (p, &ip) in idx.iter().enumerate() {
                for (q, &iq) in idx.iter().enumerate() {
                    dtd[ip * size + iq] = f64::mul_add(coef[p], coef[q], dtd[ip * size + iq]);
                }
            }
        }
        Ok(Self {
            size,
            rows,
            design,
            ata,
            dtd,
            scale,
        })
    }

    /// The regularised normal matrix at the smoothness weight `lambda`.
    fn normal_matrix(&self, lambda: f64) -> Vec<f64> {
        let size = self.size;
        let mut normal = vec![0.0; size * size];
        for (slot, (&rough, &data)) in normal.iter_mut().zip(self.dtd.iter().zip(&self.ata)) {
            *slot = lambda.mul_add(rough, data);
        }
        for col in 0..size {
            normal[col * size + col] = RIDGE.mul_add(self.scale, normal[col * size + col]);
        }
        normal
    }

    /// `A^T rhs` for a right-hand side of `rows` entries.
    fn at_times(&self, rhs: &[f64]) -> Vec<f64> {
        let size = self.size;
        let mut out = vec![0.0; size];
        for row in 0..self.rows {
            for col in 0..size {
                out[col] = self.design[row * size + col].mul_add(rhs[row], out[col]);
            }
        }
        out
    }

    /// `A s`: the fitted value of every data row.
    fn apply_design_matrix(&self, response: &[f64]) -> Vec<f64> {
        let size = self.size;
        (0..self.rows)
            .map(|row| {
                let mut sum = 0.0;
                for col in 0..size {
                    sum = self.design[row * size + col].mul_add(response[col], sum);
                }
                sum
            })
            .collect()
    }
}

/// The right-hand sides per channel: the measured transmittances of the filters, then 1 for the
/// white row.
fn targets_of(filters: &[ReferenceFilter]) -> [Vec<f64>; 3] {
    let rows = filters.len() + 1;
    let mut targets = [vec![0.0; rows], vec![0.0; rows], vec![0.0; rows]];
    for (channel, column) in targets.iter_mut().enumerate() {
        for (row, filter) in filters.iter().enumerate() {
            column[row] = filter.measured_rgb[channel];
        }
        column[filters.len()] = 1.0;
    }
    targets
}

/// The result of the cross-validation over the smoothness weights.
struct LambdaSearch {
    grid: [f64; LAMBDA_GRID_LEN],
    gcv: [f64; LAMBDA_GRID_LEN],
    /// The trace of the hat matrix per candidate.
    traces: [f64; LAMBDA_GRID_LEN],
    /// The chosen candidate.
    index: usize,
}

/// Generalised cross-validation of the unconstrained fit over the fixed lambda grid.
///
/// # Panics
/// Panics if the lambda grid index does not fit `i32`, which the fixed grid length never
/// produces.
fn search_lambda(system: &System, targets: &[Vec<f64>; 3]) -> LambdaSearch {
    let (size, rows) = (system.size, system.rows);
    let mut grid = [0.0; LAMBDA_GRID_LEN];
    let mut gcv = [f64::INFINITY; LAMBDA_GRID_LEN];
    let mut traces = [0.0; LAMBDA_GRID_LEN];
    let rows_f = rows as f64;
    for candidate in 0..LAMBDA_GRID_LEN {
        grid[candidate] = system.scale
            * 10f64.powi(
                LAMBDA_FIRST_EXPONENT
                    + i32::try_from(candidate)
                        .expect("the lambda grid index is far below i32::MAX"),
            );
        let Some(factor) = cholesky(&system.normal_matrix(grid[candidate]), size) else {
            continue;
        };
        let mut rss = 0.0;
        for column in targets {
            let response = cholesky_solve(&factor, size, &system.at_times(column));
            let fitted = system.apply_design_matrix(&response);
            for row in 0..rows {
                let residual = column[row] - fitted[row];
                rss = f64::mul_add(residual, residual, rss);
            }
        }
        let mut trace = 0.0;
        for row in 0..rows {
            let design_row = &system.design[row * size..(row + 1) * size];
            let solved = cholesky_solve(&factor, size, design_row);
            trace += design_row
                .iter()
                .zip(&solved)
                .map(|(p, q)| p * q)
                .sum::<f64>();
        }
        traces[candidate] = trace;
        let free = rows_f - trace;
        if free > GCV_MIN_DOF_FRACTION * rows_f {
            let denominator = free / rows_f;
            gcv[candidate] = (rss / (3.0 * rows_f)) / (denominator * denominator);
        }
    }
    let mut index = LAMBDA_GRID_LEN - 1;
    let mut best = f64::INFINITY;
    for (candidate, &score) in gcv.iter().enumerate() {
        if score < best {
            best = score;
            index = candidate;
        }
    }
    LambdaSearch {
        grid,
        gcv,
        traces,
        index,
    }
}

/// The final non-negative fit of every channel.
struct FinalFit {
    sensitivity: [[f64; GRID_LEN]; 3],
    channel_rms: [f64; 3],
    square_sum: f64,
}

/// Final non-negative fit per channel. The white row (`sum omega s = 1`) is one least-squares
/// row among the others, so the fit does not meet it exactly; the model's ratios are
/// `fitted_k / fitted_white`. The response is rescaled to meet the white row, which leaves
/// those ratios as they are, and the residuals are those of the ratios.
fn final_fit(
    system: &System,
    normal: &[f64],
    targets: &[Vec<f64>; 3],
    filter_count: usize,
) -> FinalFit {
    let mut fit = FinalFit {
        sensitivity: [[0.0; GRID_LEN]; 3],
        channel_rms: [0.0; 3],
        square_sum: 0.0,
    };
    for (channel, column) in targets.iter().enumerate() {
        let mut response = nnls_normal(normal, &system.at_times(column), system.size);
        let fitted = system.apply_design_matrix(&response);
        let white_fit = fitted[filter_count];
        let norm = if white_fit > 0.0 { white_fit } else { 1.0 };
        let mut channel_sum = 0.0;
        for row in 0..filter_count {
            let residual = column[row] - fitted[row] / norm;
            channel_sum = f64::mul_add(residual, residual, channel_sum);
        }
        fit.square_sum += channel_sum;
        fit.channel_rms[channel] = (channel_sum / filter_count as f64).sqrt();
        for value in &mut response {
            *value /= norm;
        }
        fit.sensitivity[channel].copy_from_slice(&response);
    }
    fit
}

/// Solve for the camera response from reference filters (tier 2).
///
/// The returned response is normalised so that `sum omega_i S_c(i) = 1` for each channel
/// (module docs). The result is a pure function of the inputs.
///
/// # Errors
/// Fewer than [`MIN_REFERENCE_FILTERS`] filters, an invalid backlight, a numerically
/// singular system, or filters that are too alike to constrain the response (effective degrees
/// of freedom below [`MIN_EFFECTIVE_DOF`]).
pub fn calibrate_from_filters(
    filters: &[ReferenceFilter],
    backlight: &[f64; GRID_LEN],
) -> Result<(CameraResponse, CalibrationReport), SpectralError> {
    if filters.len() < MIN_REFERENCE_FILTERS {
        return Err(SpectralError::TooFewFilters {
            found: filters.len(),
            required: MIN_REFERENCE_FILTERS,
        });
    }
    let omega = backlight_weights(backlight)?;
    let system = System::new(filters, &omega)?;
    let targets = targets_of(filters);
    let search = search_lambda(&system, &targets);
    let lambda = search.grid[search.index];
    let normal = system.normal_matrix(lambda);
    if cholesky(&normal, system.size).is_none() {
        return Err(SpectralError::Singular);
    }
    // Copies of one filter satisfy the filter count and leave the prior to decide the answer:
    // the fit must be able to use at least this many independent combinations of the data.
    if search.traces[search.index] < MIN_EFFECTIVE_DOF {
        return Err(SpectralError::DegenerateFilters {
            effective_dof: search.traces[search.index],
            required: MIN_EFFECTIVE_DOF,
        });
    }
    let fit = final_fit(&system, &normal, &targets, filters.len());
    let report = CalibrationReport {
        filter_count: filters.len(),
        lambda_grid: search.grid,
        gcv: search.gcv,
        lambda_index: search.index,
        lambda,
        effective_dof: search.traces[search.index],
        residual_rms: (fit.square_sum / (3.0 * filters.len() as f64)).sqrt(),
        channel_residual_rms: fit.channel_rms,
        condition_estimate: condition_estimate(&normal, system.size),
    };
    let response = CameraResponse::from_grid(fit.sensitivity, ResponseTier::FilterCalibrated)?;
    Ok((response, report))
}
