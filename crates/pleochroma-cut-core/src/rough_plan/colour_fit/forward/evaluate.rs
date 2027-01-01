//! Evaluating candidate absorptions on the stored records, with analytic derivatives.
//!
//! For view `v`, pixel `p` and color channel `c`,
//!
//! ```text
//! rgb_c = sum_pt w_c(pt) * sum_r weight_r * chroma_rc * exp(-sum_z alpha_z(lambda_pt) * lengths_rz)
//! ```
//!
//! over the evaluation points `pt` of the spectral setup and the records `r` of the point's bin.
//! The weights `w_c` fold the camera sensitivity, the backlight spectrum and the wavelength step
//! and sum to 1 per channel, so the result is the camera RGB of the stone relative to the empty
//! backlit rig, which is what the transmittance images hold. `chroma_rc` is the record's
//! per-channel factor of the light, a table lookup of its one-byte code; a view whose light is
//! grey stores no codes and the factor is 1 (the evaluation is then the same arithmetic as without
//! color).
//!
//! The derivative with respect to a model parameter `j` is
//! `-sum_pt w_c(pt) sum_z (sum_r e_rc lengths_rz) dalpha_z(lambda_pt)/dp_j` with
//! `e_rc = weight_r chroma_rc exp(-tau_r)`: one pass over the records collects the per-zone sums
//! of every channel, then the parameters are contracted once per pixel.

use std::sync::atomic::{AtomicBool, Ordering};

use pleochroma::cast::f64_to_f32;

use super::{
    ForwardError,
    parallel::run_indexed,
    records::{CHROMA_MAX_CODE, ForwardRecords, ViewRecords, chroma_decode},
};
use crate::rough_plan::photometry::WorkingGrid;

/// A spectral absorption model with parameters: what the solver fits.
///
/// Zones are in length-array order (0 is the base zone). Wavelengths are in nm, absorption in
/// 1/mm.
pub trait SpectralModel: Sync {
    /// The number of parameters.
    fn n_params(&self) -> usize;

    /// The absorption coefficient of `zone` at `lambda_nm` for `params` (`n_params()` values).
    fn alpha(&self, zone: usize, lambda_nm: f64, params: &[f64]) -> f64;

    /// The derivative of [`alpha`](Self::alpha) with respect to every parameter. `out` has
    /// `n_params()` entries and must be fully overwritten (zero for parameters the zone does not
    /// depend on).
    fn dalpha(&self, zone: usize, lambda_nm: f64, params: &[f64], out: &mut [f64]);
}

/// The predicted camera RGB of one view on its working grid.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewPrediction {
    /// The rig view index.
    pub view: usize,
    /// The working grid.
    pub grid: WorkingGrid,
    /// Linear camera RGB relative to the empty rig, per working pixel; zero where invalid.
    pub rgb: Vec<[f32; 3]>,
    /// Whether the pixel has records (not masked, not dropped).
    pub valid: Vec<bool>,
}

/// One pixel as seen by [`for_each_pixel_jacobian`].
#[derive(Debug, Clone, Copy)]
pub struct PixelJacobian<'a> {
    /// The index of the view in the records.
    pub view_slot: usize,
    /// The rig view index.
    pub view: usize,
    /// The working pixel index in the view's grid.
    pub pixel: usize,
    /// The predicted camera RGB.
    pub rgb: [f64; 3],
    /// `jacobian[channel * n_params + param]`.
    pub jacobian: &'a [f64],
    /// The Monte-Carlo variance of the pixel's mean transmittance (see
    /// [`ViewRecords::mc_variance`]).
    pub mc_variance: f32,
    /// The pixel's status bits.
    pub status: u8,
}

/// The tables of one evaluation: `alpha[pt * nz + z]`, `dalpha[(pt * nz + z) * n_params + j]`, and
/// the factor of every chroma code.
struct Tables {
    alpha: Vec<f64>,
    dalpha: Vec<f64>,
    n_params: usize,
    chroma: Vec<f64>,
}

/// The factor of every chroma code, indexed by the code.
fn chroma_table() -> Vec<f64> {
    (0..=CHROMA_MAX_CODE).map(chroma_decode).collect()
}

struct Scratch {
    /// `grad[(pt * nz + z) * 3 + c]`: the sum over the records of `e_rc * lengths_rz`.
    grad: Vec<f64>,
    jac: Vec<f64>,
}

impl Scratch {
    fn new(records: &ForwardRecords, tables: &Tables) -> Self {
        Self {
            grad: vec![0.0; records.spectral.eval_points.len() * records.n_zones * 3],
            jac: vec![0.0; 3 * tables.n_params],
        }
    }
}

fn eval_pixel(
    records: &ForwardRecords,
    view: &ViewRecords,
    p: usize,
    tables: &Tables,
    scratch: &mut Scratch,
) -> [f64; 3] {
    let nz = records.n_zones;
    let points = &records.spectral.eval_points;
    let traced = records.spectral.traced_bins;
    let np = tables.n_params;
    let with_jac = np > 0;
    if with_jac {
        scratch.grad.fill(0.0);
    }
    let mut rgb = [0.0_f64; 3];
    for (k, point) in points.iter().enumerate() {
        let alpha = &tables.alpha[k * nz..(k + 1) * nz];
        let slice = view.pixel_records(p, point.bin, traced);
        // Three codes per record, or none when the light is grey: then one sum serves all
        // channels (and the arithmetic is that of a record without color).
        let codes = slice.chroma_codes();
        let grey = codes.is_empty();
        let mut sum = [0.0_f64; 3];
        for (i, record) in slice.raw().enumerate() {
            // `nz` lengths and then the weight; a record of another stride (records built by
            // hand) is skipped instead of being read at the wrong offsets.
            let Some((&weight, lengths)) = record.split_last().filter(|(_, l)| l.len() == nz)
            else {
                continue;
            };
            let mut tau = 0.0_f64;
            for (&a, &length) in alpha.iter().zip(lengths) {
                tau = a.mul_add(f64::from(length), tau);
            }
            let e = f64::from(weight) * (-tau).exp();
            if grey {
                sum[0] += e;
                if with_jac {
                    for (z, &length) in lengths.iter().enumerate() {
                        let at = (k * nz + z) * 3;
                        scratch.grad[at] = e.mul_add(f64::from(length), scratch.grad[at]);
                    }
                }
            } else {
                for c in 0..3 {
                    let e_c = e * tables.chroma[usize::from(codes[3 * i + c])];
                    sum[c] += e_c;
                    if with_jac {
                        for (z, &length) in lengths.iter().enumerate() {
                            let at = (k * nz + z) * 3 + c;
                            scratch.grad[at] = e_c.mul_add(f64::from(length), scratch.grad[at]);
                        }
                    }
                }
            }
        }
        if grey {
            sum = [sum[0]; 3];
            if with_jac {
                for z in 0..nz {
                    let at = (k * nz + z) * 3;
                    scratch.grad[at + 1] = scratch.grad[at];
                    scratch.grad[at + 2] = scratch.grad[at];
                }
            }
        }
        for ((channel, &weight), &s) in rgb.iter_mut().zip(&point.weight).zip(&sum) {
            *channel = weight.mul_add(s, *channel);
        }
    }
    if with_jac {
        scratch.jac.fill(0.0);
        for (k, point) in points.iter().enumerate() {
            for z in 0..nz {
                let d = &tables.dalpha[(k * nz + z) * np..(k * nz + z + 1) * np];
                for c in 0..3 {
                    let g = scratch.grad[(k * nz + z) * 3 + c];
                    if g == 0.0 {
                        continue;
                    }
                    let factor = -point.weight[c] * g;
                    for (j, &dj) in d.iter().enumerate() {
                        scratch.jac[c * np + j] = factor.mul_add(dj, scratch.jac[c * np + j]);
                    }
                }
            }
        }
    }
    rgb
}

fn plain_tables(records: &ForwardRecords, alpha: &dyn Fn(usize, f64) -> f64) -> Tables {
    let nz = records.n_zones;
    let mut table = Vec::with_capacity(records.spectral.eval_points.len() * nz);
    for point in &records.spectral.eval_points {
        for z in 0..nz {
            table.push(alpha(z, point.lambda_nm));
        }
    }
    Tables {
        alpha: table,
        dalpha: Vec::new(),
        n_params: 0,
        chroma: chroma_table(),
    }
}

fn model_tables(
    records: &ForwardRecords,
    params: &[f64],
    model: &dyn SpectralModel,
) -> Result<Tables, ForwardError> {
    let np = model.n_params();
    if params.len() != np {
        return Err(ForwardError::BadOptions(
            "the parameter vector does not match the model",
        ));
    }
    let nz = records.n_zones;
    let points = &records.spectral.eval_points;
    let mut alpha = Vec::with_capacity(points.len() * nz);
    let mut dalpha = vec![0.0; points.len() * nz * np];
    for (k, point) in points.iter().enumerate() {
        for z in 0..nz {
            alpha.push(model.alpha(z, point.lambda_nm, params));
            let at = (k * nz + z) * np;
            model.dalpha(z, point.lambda_nm, params, &mut dalpha[at..at + np]);
        }
    }
    Ok(Tables {
        alpha,
        dalpha,
        n_params: np,
        chroma: chroma_table(),
    })
}

/// Pixels per parallel task.
const CHUNK: usize = 256;

fn run_view(records: &ForwardRecords, slot: usize, tables: &Tables) -> ViewPrediction {
    let view = &records.views[slot];
    let n = view.pixel_count();
    let chunks = n.div_ceil(CHUNK);
    let cancel = AtomicBool::new(false);
    // f32 is the prediction storage precision; values are in the normal float range.
    let work = |chunk: usize| {
        let (first, last) = (chunk * CHUNK, ((chunk + 1) * CHUNK).min(n));
        let mut scratch = Scratch::new(records, tables);
        let mut rgb = Vec::with_capacity(last - first);
        for p in first..last {
            if view.is_valid(p) {
                let value = eval_pixel(records, view, p, tables, &mut scratch);
                rgb.push(value.map(f64_to_f32));
            } else {
                rgb.push([0.0; 3]);
            }
        }
        rgb
    };
    let parts = run_indexed(chunks, 0, &cancel, &work, &mut |_| {});
    let mut rgb = Vec::with_capacity(n);
    for part in parts.into_iter().flatten() {
        rgb.extend(part);
    }
    let valid = (0..n).map(|p| view.is_valid(p)).collect();
    ViewPrediction {
        view: view.view,
        grid: view.grid,
        rgb,
        valid,
    }
}

/// The camera RGB of every view for the absorption `alpha(zone, lambda_nm)` in 1/mm (zone 0 is
/// the base zone), computed on the stored records without tracing.
#[must_use]
pub fn evaluate(
    records: &ForwardRecords,
    alpha: &dyn Fn(usize, f64) -> f64,
) -> Vec<ViewPrediction> {
    let tables = plain_tables(records, alpha);
    (0..records.views.len())
        .map(|slot| run_view(records, slot, &tables))
        .collect()
}

/// How [`fold_pixel_jacobian`] cuts and runs a pass.
#[derive(Debug, Clone, Copy)]
pub struct FoldPlan<'a> {
    /// Pixels per partial (at least 1).
    pub chunk_pixels: usize,
    /// Threads (0 is all cores).
    pub threads: usize,
    /// Raised to stop the pass between chunks.
    pub cancel: &'a AtomicBool,
}

/// Folds every valid pixel into per-chunk partials on `threads` threads (0 is all cores, as for
/// [`ForwardOptions::threads`](super::ForwardOptions::threads); never more than there are
/// chunks).
///
/// Returns the partials in chunk order: view by view, `chunk_pixels` pixels per partial (the last
/// of a view may be shorter). Each chunk is visited serially in pixel order from `new_partial()`,
/// so the partials depend on `chunk_pixels` only, never on `threads`: a caller that combines them
/// in order gets the same answer for any thread count. This is the parallel form of
/// [`for_each_pixel_jacobian`] for the normal equations, which cost about a second serially at
/// full size. A raised `cancel` of the plan stops the fold between chunks.
///
/// # Errors
///
/// [`ForwardError::BadOptions`] when `params` does not have `model.n_params()` entries;
/// [`ForwardError::Cancelled`] when the plan's `cancel` was raised.
pub fn fold_pixel_jacobian<P: Send>(
    records: &ForwardRecords,
    params: &[f64],
    model: &dyn SpectralModel,
    plan: &FoldPlan<'_>,
    new_partial: &(dyn Fn() -> P + Sync),
    visit: &(dyn Fn(&mut P, PixelJacobian<'_>) + Sync),
) -> Result<Vec<P>, ForwardError> {
    let FoldPlan {
        chunk_pixels,
        threads,
        cancel,
    } = *plan;
    let tables = model_tables(records, params, model)?;
    let chunk_pixels = chunk_pixels.max(1);
    let mut tasks: Vec<(usize, usize, usize)> = Vec::new();
    for (slot, view) in records.views.iter().enumerate() {
        let n = view.pixel_count();
        for first in (0..n).step_by(chunk_pixels) {
            tasks.push((slot, first, (first + chunk_pixels).min(n)));
        }
    }
    let work = |t: usize| {
        let (slot, first, last) = tasks[t];
        let view = &records.views[slot];
        let mut scratch = Scratch::new(records, &tables);
        let mut partial = new_partial();
        for p in first..last {
            if !view.is_valid(p) {
                continue;
            }
            let rgb = eval_pixel(records, view, p, &tables, &mut scratch);
            visit(
                &mut partial,
                PixelJacobian {
                    view_slot: slot,
                    view: view.view,
                    pixel: p,
                    rgb,
                    jacobian: &scratch.jac,
                    mc_variance: view.mc_variance[p],
                    status: view.status[p],
                },
            );
        }
        partial
    };
    let parts = run_indexed(tasks.len(), threads, cancel, &work, &mut |_| {});
    if parts.iter().any(Option::is_none) {
        // `run_indexed` leaves a task `None` only when `cancel` was raised before it started.
        return Err(ForwardError::Cancelled);
    }
    Ok(parts.into_iter().flatten().collect())
}

/// Calls `visit` for every valid pixel of every view, in view then pixel order.
///
/// The visitor gets the prediction and its derivatives in `f64`. The sweep is serial and
/// allocation-free per pixel. `cancel` is read before every pixel, so a raised flag ends the
/// sweep within one pixel.
///
/// # Errors
///
/// [`ForwardError::BadOptions`] when `params` does not have `model.n_params()` entries;
/// [`ForwardError::Cancelled`] when `cancel` was raised.
pub fn for_each_pixel_jacobian(
    records: &ForwardRecords,
    params: &[f64],
    model: &dyn SpectralModel,
    cancel: &AtomicBool,
    visit: &mut dyn FnMut(PixelJacobian<'_>),
) -> Result<(), ForwardError> {
    let tables = model_tables(records, params, model)?;
    let mut scratch = Scratch::new(records, &tables);
    for (slot, view) in records.views.iter().enumerate() {
        for p in 0..view.pixel_count() {
            if cancel.load(Ordering::Relaxed) {
                return Err(ForwardError::Cancelled);
            }
            if !view.is_valid(p) {
                continue;
            }
            let rgb = eval_pixel(records, view, p, &tables, &mut scratch);
            visit(PixelJacobian {
                view_slot: slot,
                view: view.view,
                pixel: p,
                rgb,
                jacobian: &scratch.jac,
                mc_variance: view.mc_variance[p],
                status: view.status[p],
            });
        }
    }
    Ok(())
}

/// [`for_each_pixel_jacobian`] for the pixels of the view in `slot` only, in pixel order.
///
/// The prediction of a pixel does not depend on the other views, so the visits are those of that
/// view in a pass over all views. `cancel` is read before every pixel.
///
/// # Errors
///
/// [`ForwardError::BadOptions`] when `params` does not have `model.n_params()` entries or `slot`
/// is not a view of `records`; [`ForwardError::Cancelled`] when `cancel` was raised.
pub fn for_each_pixel_jacobian_in_view(
    records: &ForwardRecords,
    params: &[f64],
    model: &dyn SpectralModel,
    slot: usize,
    cancel: &AtomicBool,
    visit: &mut dyn FnMut(PixelJacobian<'_>),
) -> Result<(), ForwardError> {
    let tables = model_tables(records, params, model)?;
    let view = records.views.get(slot).ok_or(ForwardError::BadOptions(
        "the view slot is not a view of the records",
    ))?;
    let mut scratch = Scratch::new(records, &tables);
    for p in 0..view.pixel_count() {
        if cancel.load(Ordering::Relaxed) {
            return Err(ForwardError::Cancelled);
        }
        if !view.is_valid(p) {
            continue;
        }
        let rgb = eval_pixel(records, view, p, &tables, &mut scratch);
        visit(PixelJacobian {
            view_slot: slot,
            view: view.view,
            pixel: p,
            rgb,
            jacobian: &scratch.jac,
            mc_variance: view.mc_variance[p],
            status: view.status[p],
        });
    }
    Ok(())
}
