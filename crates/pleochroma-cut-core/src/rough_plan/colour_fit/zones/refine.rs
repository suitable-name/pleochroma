//! Joint refinement of the zone boundaries: with the colors fitted by the solver, the boundary
//! offsets and radii are moved to lower the photo residual.
//!
//! # Method
//!
//! The unknowns are the unlocked boundary parameters of the zones: the offset of a half space, the
//! two offsets of a slab, the outer (and a non-zero inner) radius of a cylinder or prism. Angles,
//! axes, phases and mesh shells are not refined.
//!
//! For a candidate geometry the forward tracer is run again (its disk cache makes a repeat of
//! the same geometry free) and the colors of all zones are refitted (the fit of
//! [`fit_records_with`] without the metamer search: the loop reads only the residuals), starting
//! from the solution of the base geometry (see [`refine_zone_geometry`]); the
//! residual vector is the whitened residual of the fit, pixel by pixel and channel by channel
//! ("variable projection": the colors are always at their optimum for the geometry).
//!
//! Each iteration then does one Gauss-Newton step on that vector: the Jacobian by forward
//! differences with [`RefineOptions::step_mm`] (a backward difference when the forward step would
//! make the zoning invalid), normal equations with a Levenberg damping relative to the diagonal,
//! each component of the step limited to [`RefineOptions::max_move_mm`]. The step is accepted only
//! when the sum of squared residuals over the pixels valid in both evaluations falls by at least
//! `min_gain` (relative). Otherwise the damping is raised tenfold and the step retried, at most
//! three tries; when none is accepted the iteration stops. [`RefineOptions::max_iterations`]
//! iterations run at most (default [`DEFAULT_REFINE_ITERATIONS`] = 3, configurable up to
//! [`MAX_REFINE_ITERATIONS`]); the loop also stops early when a step brings less than `min_gain`.
//! Each iteration costs at most `parameters` Jacobian evaluations plus three trial evaluations,
//! each of them a full trace and fit. A step whose every component is negligible is not tried: it
//! would evaluate the unchanged geometry and the loop would stop on it anyway.
//!
//! Every evaluation traces the rig again, on purpose. The zones never steer a ray: they only
//! split each interior leg into per-zone lengths. But the records of a pixel are its sample
//! paths compressed in per-zone length space, so records for another geometry can only be
//! rebuilt from the interior legs of every sample: about 2.6 GB per view of 60 000 pixels at 256
//! samples and three legs (four times that with adaptive sampling), against at most about 8 MB of
//! records. The trace is 0.1 % of an evaluation (measured at 32 and 64 pixels across, see
//! `tests_timing_refine`); the inner fit is the rest, and it starts warm from the base
//! evaluation (see [`refine_zone_geometry`]).
//!
//! The generic [`refine_with`] takes the evaluation as a closure that gets the candidate zoning
//! and the base evaluation the candidate is a trial of (`None` for the first evaluation); the unit
//! tests drive it with an analytic residual that ignores the base. [`refine_zone_geometry`] is the production wrapper around the forward
//! tracer and the solver.

use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicBool, Ordering},
};

use pleochroma::optics::zoning::{ZoneShape, ZonedAbsorption, ZoningError};

use super::{
    edit::{ZoneLocks, ZoneParameter, parameter_value, set_parameter_value},
    overlay::{OverlayOptions, surface_traces},
};
use crate::rough_plan::colour_fit::{
    forward::{ForwardInput, trace_rig},
    solve::{ColourFit, FitConfig, FitError, FitInputs, FitStarts, fit_records_with},
};

/// The default number of refinement iterations.
pub const DEFAULT_REFINE_ITERATIONS: usize = 3;

/// The largest accepted [`RefineOptions::max_iterations`] (a sanity bound: every iteration costs
/// up to `parameters + 3` full traces and fits).
pub const MAX_REFINE_ITERATIONS: usize = 25;

/// Settings of the refinement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RefineOptions {
    /// The iterations to run at most, from 1 up to [`MAX_REFINE_ITERATIONS`] (default
    /// [`DEFAULT_REFINE_ITERATIONS`]). The loop stops earlier once a step gains less than
    /// `min_gain`.
    pub max_iterations: usize,
    /// The finite-difference step of an offset or radius, mm (default 0.15).
    pub step_mm: f64,
    /// The Levenberg damping relative to the diagonal (default 1e-3).
    pub damping: f64,
    /// The largest change of one parameter in one step, mm (default 1).
    pub max_move_mm: f64,
    /// The relative fall of the sum of squares a step must bring (default 1e-4).
    pub min_gain: f64,
}

impl Default for RefineOptions {
    fn default() -> Self {
        Self {
            max_iterations: DEFAULT_REFINE_ITERATIONS,
            step_mm: 0.15,
            damping: 1e-3,
            max_move_mm: 1.0,
            min_gain: 1e-4,
        }
    }
}

impl RefineOptions {
    fn validate(&self) -> Result<(), RefineError> {
        let ok = |v: f64| v.is_finite() && v > 0.0;
        if self.max_iterations == 0
            || self.max_iterations > MAX_REFINE_ITERATIONS
            || !(ok(self.step_mm) && ok(self.damping) && ok(self.max_move_mm))
            || !(self.min_gain.is_finite() && self.min_gain >= 0.0)
        {
            return Err(RefineError::BadOptions);
        }
        Ok(())
    }
}

/// Why a refinement could not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefineError {
    /// The trace or the fit failed.
    Fit(FitError),
    /// Every boundary parameter is locked, or the zoning has none to refine.
    NoFreeParameters,
    /// The starting zoning does not validate.
    BadZoning(ZoningError),
    /// A setting is out of range.
    BadOptions,
    /// The cancel flag was raised.
    Cancelled,
}

impl std::fmt::Display for RefineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fit(e) => write!(f, "{e}"),
            Self::NoFreeParameters => write!(f, "there is no unlocked boundary to refine"),
            Self::BadZoning(e) => write!(f, "{e}"),
            Self::BadOptions => write!(f, "the refinement settings are out of range"),
            Self::Cancelled => write!(f, "the refinement was cancelled"),
        }
    }
}

impl std::error::Error for RefineError {}

impl From<FitError> for RefineError {
    fn from(e: FitError) -> Self {
        match e {
            FitError::Cancelled => Self::Cancelled,
            other => Self::Fit(other),
        }
    }
}

/// What one geometry gives: the whitened residual vector and which entries are valid.
#[derive(Debug, Clone, PartialEq)]
pub struct Evaluation {
    /// The residuals, three channels per pixel, view after view; zero where invalid.
    pub residuals: Vec<f64>,
    /// Whether each entry entered the fit.
    pub valid: Vec<bool>,
    /// The fit behind it (absent for a synthetic evaluation).
    pub fit: Option<ColourFit>,
    /// The solution of every model of that fit: the warm start of the fits of the trials that
    /// have this evaluation as their base (absent for a synthetic evaluation).
    pub starts: Option<FitStarts>,
}

impl Evaluation {
    /// This evaluation with the solutions `starts` of its fit kept for warm starts.
    #[must_use]
    pub fn with_starts(mut self, starts: FitStarts) -> Self {
        self.starts = Some(starts);
        self
    }

    /// The residual vector of a fit (without a warm start for later fits).
    #[must_use]
    pub fn from_fit(fit: ColourFit) -> Self {
        let mut residuals = Vec::new();
        let mut valid = Vec::new();
        for map in &fit.residuals {
            let pixels = map.whitened.iter().zip(&map.valid);
            for (rgb, &ok) in pixels.take(map.width * map.height) {
                for &channel in rgb {
                    residuals.push(if ok { f64::from(channel) } else { 0.0 });
                    valid.push(ok);
                }
            }
        }
        Self {
            residuals,
            valid,
            fit: Some(fit),
            starts: None,
        }
    }
}

/// One parameter that moved.
#[derive(Debug, Clone, PartialEq)]
pub struct ParameterMove {
    /// The zone index (1..).
    pub zone: usize,
    /// The parameter.
    pub parameter: ZoneParameter,
    /// The value before, mm.
    pub before: f64,
    /// The value after, mm.
    pub after: f64,
}

/// The outcome of a refinement.
#[derive(Debug, Clone, PartialEq)]
pub struct RefineResult {
    /// The refined zoning (the input when no step helped).
    pub zoned: ZonedAbsorption,
    /// The fit at the refined geometry (absent for a synthetic evaluation).
    pub fit: Option<ColourFit>,
    /// The accepted steps.
    pub iterations: usize,
    /// The geometries evaluated (traces and fits).
    pub evaluations: usize,
    /// How many of those evaluations were handed a base with a warm start (every one but the
    /// first, when the evaluator keeps the solutions of its fits).
    pub warm_fits: usize,
    /// How every free parameter moved.
    pub moves: Vec<ParameterMove>,
    /// The summed squared whitened residual of the starting geometry, over the entries valid in
    /// that evaluation.
    pub chi2_before: f64,
    /// And of the refined one, over the entries valid in its own evaluation. When the valid
    /// entries differ between the two the two sums are not over the same pixels and are not
    /// comparable; a step is accepted by the sums over the entries valid in both.
    pub chi2_after: f64,
    /// The zones (1..) whose boundary no longer meets the mesh surface at the refined geometry:
    /// the zone has moved off the stone or swallows it. Only [`refine_zone_geometry`], which
    /// has the mesh, fills it.
    pub detached_zones: Vec<usize>,
}

/// A progress report: the geometries evaluated so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefineProgress {
    /// The iteration under way (0-based).
    pub iteration: usize,
    /// The evaluations finished.
    pub evaluations: usize,
}

fn boundary_parameters(shape: &ZoneShape) -> Vec<ZoneParameter> {
    match shape {
        ZoneShape::HalfSpace { .. } => vec![ZoneParameter::Offset],
        ZoneShape::Slab { .. } => vec![ZoneParameter::OffsetMin, ZoneParameter::OffsetMax],
        ZoneShape::CoaxialCylinder { r_in, .. } | ZoneShape::CoaxialPrism { r_in, .. } => {
            if *r_in > 0.0 {
                vec![ZoneParameter::RIn, ZoneParameter::ROut]
            } else {
                vec![ZoneParameter::ROut]
            }
        }
        ZoneShape::Sector { .. } | ZoneShape::MeshShell { .. } => Vec::new(),
    }
}

/// The unlocked boundary parameters, zone by zone.
#[must_use]
pub fn free_parameters(zoned: &ZonedAbsorption, locks: &ZoneLocks) -> Vec<(usize, ZoneParameter)> {
    let mut out = Vec::new();
    for (i, zone) in zoned.zones.iter().enumerate() {
        for parameter in boundary_parameters(&zone.shape) {
            if !locks.is_locked(i + 1, parameter) {
                out.push((i + 1, parameter));
            }
        }
    }
    out
}

fn read(zoned: &ZonedAbsorption, zone: usize, parameter: ZoneParameter) -> Option<f64> {
    zoned
        .zones
        .get(zone - 1)
        .and_then(|z| parameter_value(&z.shape, parameter))
}

/// `zoned` with each free parameter moved by `delta` (same order as `free`); `None` when the
/// result does not validate.
fn moved(
    zoned: &ZonedAbsorption,
    free: &[(usize, ZoneParameter)],
    delta: &[f64],
) -> Option<ZonedAbsorption> {
    let mut out = zoned.clone();
    for (&(zone, parameter), d) in free.iter().zip(delta) {
        let value = read(zoned, zone, parameter)? + d;
        if !set_parameter_value(&mut out.zones.get_mut(zone - 1)?.shape, parameter, value) {
            return None;
        }
    }
    out.validate().ok()?;
    Some(out)
}

fn chi2(e: &Evaluation) -> f64 {
    e.residuals
        .iter()
        .zip(&e.valid)
        .filter(|(_, v)| **v)
        .map(|(r, _)| r * r)
        .sum()
}

/// The sums of squares of two evaluations over the entries valid in both.
fn paired_chi2(a: &Evaluation, b: &Evaluation) -> (f64, f64) {
    let mut sa = 0.0;
    let mut sb = 0.0;
    for i in 0..a.residuals.len() {
        if a.valid[i] && b.valid[i] {
            let (square_a, square_b) = (
                a.residuals[i] * a.residuals[i],
                b.residuals[i] * b.residuals[i],
            );
            sa += square_a;
            sb += square_b;
        }
    }
    (sa, sb)
}

const fn check_layout(base: &Evaluation, other: &Evaluation) -> Result<(), RefineError> {
    if base.residuals.len() == other.residuals.len() && base.valid.len() == other.valid.len() {
        Ok(())
    } else {
        Err(RefineError::Fit(FitError::Numerical(
            "the residual layout changed between geometries",
        )))
    }
}

/// An evaluation must flag every residual as valid or not.
const fn check_flags(evaluation: &Evaluation) -> Result<(), RefineError> {
    if evaluation.residuals.len() == evaluation.valid.len() {
        Ok(())
    } else {
        Err(RefineError::Fit(FitError::Numerical(
            "an evaluation has a different number of validity flags than residuals",
        )))
    }
}

/// Steps with every component below this (mm) leave the geometry as it is.
const NEGLIGIBLE_STEP_MM: f64 = 1e-12;

/// The closure that evaluates a geometry, given the evaluation it starts from when there is one.
type EvaluateFn<'a> =
    dyn FnMut(&ZonedAbsorption, Option<&Evaluation>) -> Result<Evaluation, RefineError> + 'a;

/// The evaluation closure and the progress callback of one run, with the evaluations counted.
struct Run<'a> {
    evaluate: &'a mut EvaluateFn<'a>,
    on_progress: &'a mut dyn FnMut(RefineProgress),
    evaluations: usize,
    /// The evaluations that were handed a base with a warm start.
    warm_fits: usize,
}

impl Run<'_> {
    /// Evaluates `zoned` as a trial of `base` (the evaluation closure gets `base`, so that it can
    /// start from its solution), reports the progress and checks the layout of the result
    /// (against `base` when given).
    fn evaluate(
        &mut self,
        zoned: &ZonedAbsorption,
        iteration: usize,
        base: Option<&Evaluation>,
    ) -> Result<Evaluation, RefineError> {
        let evaluation = (self.evaluate)(zoned, base)?;
        self.evaluations += 1;
        if base.is_some_and(|b| b.starts.is_some()) {
            self.warm_fits += 1;
        }
        (self.on_progress)(RefineProgress {
            iteration,
            evaluations: self.evaluations,
        });
        check_flags(&evaluation)?;
        if let Some(base) = base {
            check_layout(base, &evaluation)?;
        }
        Ok(evaluation)
    }
}

/// `J^T J` (`p x p`, row-major) and `J^T r` of the Jacobian at the current geometry.
struct NormalEquations {
    jtj: Vec<f64>,
    jtr: Vec<f64>,
}

/// The Jacobian of the residuals at `current` by differences of `options.step_mm` (one
/// evaluation per free parameter), as the normal equations over the entries valid in `base`.
fn normal_equations(
    run: &mut Run<'_>,
    current: &ZonedAbsorption,
    free: &[(usize, ZoneParameter)],
    base: &Evaluation,
    options: &RefineOptions,
    iteration: usize,
) -> Result<NormalEquations, RefineError> {
    let p = free.len();
    // Only the rows valid in `base` take part, so only they are stored.
    let rows: Vec<usize> = (0..base.residuals.len())
        .filter(|&i| base.valid[i])
        .collect();
    let mut jac = vec![0.0; rows.len() * p];
    for j in 0..p {
        let mut forward_step = vec![0.0; p];
        forward_step[j] = options.step_mm;
        let (trial, sign) = if let Some(t) = moved(current, free, &forward_step) {
            (t, 1.0)
        } else {
            let mut backward = vec![0.0; p];
            backward[j] = -options.step_mm;
            match moved(current, free, &backward) {
                Some(t) => (t, -1.0),
                None => continue,
            }
        };
        let ev = run.evaluate(&trial, iteration, Some(base))?;
        for (k, &i) in rows.iter().enumerate() {
            if ev.valid[i] {
                jac[k * p + j] = (ev.residuals[i] - base.residuals[i]) / (sign * options.step_mm);
            }
        }
    }
    let mut jtj = vec![0.0; p * p];
    let mut jtr = vec![0.0; p];
    for (k, &i) in rows.iter().enumerate() {
        let row = &jac[k * p..(k + 1) * p];
        for a in 0..p {
            let gradient_term = row[a] * base.residuals[i];
            jtr[a] += gradient_term;
            for b in 0..p {
                let product = row[a] * row[b];
                jtj[a * p + b] += product;
            }
        }
    }
    Ok(NormalEquations { jtj, jtr })
}

/// One damped step from `current`: up to three tries with a tenfold larger damping each. Returns
/// the accepted geometry with its evaluation, or `None` when no try gained at least
/// `options.min_gain` (or the step is negligible).
fn damped_step(
    run: &mut Run<'_>,
    current: &ZonedAbsorption,
    free: &[(usize, ZoneParameter)],
    base: &Evaluation,
    normal: &NormalEquations,
    options: &RefineOptions,
    iteration: usize,
) -> Result<Option<(ZonedAbsorption, Evaluation)>, RefineError> {
    let p = free.len();
    let mut lambda = options.damping;
    for _attempt in 0..3 {
        let mut m = normal.jtj.clone();
        for a in 0..p {
            let damping = lambda * normal.jtj[a * p + a].max(1e-12);
            m[a * p + a] += damping;
        }
        let mut delta: Vec<f64> = normal.jtr.iter().map(|v| -v).collect();
        if !super::geometry::solve_linear(p, &mut m, &mut delta) {
            lambda *= 10.0;
            continue;
        }
        for d in &mut delta {
            *d = d.clamp(-options.max_move_mm, options.max_move_mm);
        }
        if delta.iter().all(|d| d.abs() < NEGLIGIBLE_STEP_MM) {
            // A boundary no pixel sees: every damping gives the same nothing.
            return Ok(None);
        }
        // Halve the step until the zoning stays valid.
        let mut trial = moved(current, free, &delta);
        let mut halvings = 0;
        while trial.is_none() && halvings < 4 {
            for d in &mut delta {
                *d *= 0.5;
            }
            trial = moved(current, free, &delta);
            halvings += 1;
        }
        let Some(trial) = trial else {
            lambda *= 10.0;
            continue;
        };
        let ev = run.evaluate(&trial, iteration, Some(base))?;
        let (before, after) = paired_chi2(base, &ev);
        if after < before * (1.0 - options.min_gain) {
            return Ok(Some((trial, ev)));
        }
        lambda *= 10.0;
    }
    Ok(None)
}

/// The refinement loop around an evaluation of a geometry (module docs).
///
/// `evaluate` returns the residual vector for a candidate zoning; it is called once for the
/// start, once per parameter per iteration for the Jacobian and up to three times per iteration
/// for the trial steps. `on_progress` is called after every evaluation.
///
/// `evaluate` also gets the base evaluation the candidate is a trial of: `None` for the first
/// evaluation (the start), the current base for every Jacobian column and every damped trial of
/// an iteration. When a trial is accepted it becomes the base, so the trials of the next
/// iteration get ITS evaluation (and with it its fit's solution, [`Evaluation::starts`]).
///
/// # Errors
///
/// [`RefineError`]: bad settings or zoning, no free parameter, cancellation, an evaluation that
/// holds a different number of validity flags than residuals or whose layout differs from the
/// start's, or a failure of `evaluate`.
pub fn refine_with(
    zoned: &ZonedAbsorption,
    locks: &ZoneLocks,
    options: &RefineOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(RefineProgress),
    evaluate: &mut EvaluateFn<'_>,
) -> Result<RefineResult, RefineError> {
    options.validate()?;
    zoned.validate().map_err(RefineError::BadZoning)?;
    let free = free_parameters(zoned, locks);
    if free.is_empty() {
        return Err(RefineError::NoFreeParameters);
    }
    let start_values: Vec<f64> = free
        .iter()
        .filter_map(|&(zone, parameter)| read(zoned, zone, parameter))
        .collect();
    let mut run = Run {
        evaluate,
        on_progress,
        evaluations: 0,
        warm_fits: 0,
    };
    let mut current = zoned.clone();
    let mut base = run.evaluate(&current, 0, None)?;
    let chi2_before = chi2(&base);
    let mut accepted_steps = 0_usize;

    for iteration in 0..options.max_iterations.min(MAX_REFINE_ITERATIONS) {
        if cancel.load(Ordering::Relaxed) {
            return Err(RefineError::Cancelled);
        }
        let normal = normal_equations(&mut run, &current, &free, &base, options, iteration)?;
        let Some((trial, evaluation)) = damped_step(
            &mut run, &current, &free, &base, &normal, options, iteration,
        )?
        else {
            break;
        };
        current = trial;
        base = evaluation;
        accepted_steps += 1;
    }

    let moves = free
        .iter()
        .zip(&start_values)
        .map(|(&(zone, parameter), &before)| ParameterMove {
            zone,
            parameter,
            before,
            after: read(&current, zone, parameter).unwrap_or(before),
        })
        .collect();
    let chi2_after = chi2(&base);
    Ok(RefineResult {
        zoned: current,
        fit: base.fit.take(),
        iterations: accepted_steps,
        evaluations: run.evaluations,
        warm_fits: run.warm_fits,
        moves,
        chi2_before,
        chi2_after,
        detached_zones: Vec::new(),
    })
}

/// The zones (1..) of `zoned` whose boundary does not meet the surface of `mesh`.
pub(super) fn detached_zones(
    zoned: &ZonedAbsorption,
    mesh: &crate::rough_plan::shape::RoughMesh,
) -> Vec<usize> {
    let met: BTreeSet<usize> = surface_traces(zoned, mesh, &OverlayOptions::default())
        .iter()
        .map(|trace| trace.zone)
        .collect();
    (1..=zoned.zones.len())
        .filter(|zone| !met.contains(zone))
        .collect()
}

/// Refines the zone boundaries against the photos with the real forward tracer and solver.
///
/// `inputs.forward.zones` is ignored (each candidate geometry is traced). The fit settings of
/// `inputs.config` are used with the cross-validation, the roughness search and the alignment
/// refinement switched off (they are not part of the inner loop); pass an
/// `inputs.forward.cache_dir` to reuse traces of geometries that were seen before. The zones
/// whose boundary has left the mesh are listed in [`RefineResult::detached_zones`].
///
/// Every trial geometry is fitted from the solution of the fit of its base (the evaluation the
/// loop of [`refine_with`] hands the closure: the current geometry, which is the accepted trial
/// after an accepted step); the first evaluation, which has no base, is fitted cold. A warm fit
/// is taken as it is, converged or not: the loop compares the residuals of neighboring
/// geometries, and a cold multi-start per evaluation is the cost this removes. Measured at 32
/// pixels (`tests_timing_refine`): the inner fit is 99.9 % of an evaluation, about 34 s; a warm
/// fit takes 10.5 s against 45.8 s cold and gives the same color within 0.09 CIEDE2000.
///
/// # Errors
///
/// [`RefineError`]: bad settings or zoning, no free parameter, cancellation, or a failure of the
/// trace or the fit.
pub fn refine_zone_geometry(
    inputs: &FitInputs<'_>,
    zoned: &ZonedAbsorption,
    locks: &ZoneLocks,
    options: &RefineOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(RefineProgress),
) -> Result<RefineResult, RefineError> {
    let config = FitConfig {
        lovo: false,
        roughness: None,
        alignment: None,
        ..inputs.config.clone()
    };
    let mut evaluate = |candidate: &ZonedAbsorption,
                        base: Option<&Evaluation>|
     -> Result<Evaluation, RefineError> {
        let forward = ForwardInput {
            zones: Some(candidate),
            ..inputs.forward
        };
        let records = trace_rig(&forward, cancel, &mut |_| {})
            .map_err(|e| RefineError::from(FitError::from(e)))?;
        // The trial's fit starts from the base's solution, taken as it is (`trusted`); the first
        // evaluation has no base and is fitted cold.
        let warm = base
            .and_then(|b| b.starts.as_ref())
            .map(|starts| FitStarts {
                trusted: true,
                ..starts.clone()
            });
        let (fit, starts) = fit_records_with(
            &records,
            inputs.observed,
            &config,
            cancel,
            &mut |_| {},
            false,
            warm.as_ref(),
        )?;
        Ok(Evaluation::from_fit(fit).with_starts(starts))
    };
    let mut result = refine_with(zoned, locks, options, cancel, on_progress, &mut evaluate)?;
    result.detached_zones = detached_zones(&result.zoned, inputs.forward.mesh);
    Ok(result)
}
