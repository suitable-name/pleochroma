//! The optical objective that [`optimize_design`](super::optimize_design) minimizes.
//!
//! [`ObjectiveWeights`], [`ObjectiveComponents`] and [`ObjectiveFidelity`] are its types, and
//! [`evaluate_objective`] measures it. The parent module's "Cost" section explains the
//! fidelity split.

use glam::DVec3;
use pleochroma::{
    color::metrics::{
        FaceUpTone, FinishedStone, GemOpticalMetrics, StoneOutline, WorkerSpawnError,
        evaluate_all_axes_profiles_finished_threaded,
        evaluate_all_axes_profiles_stepped_finished_threaded,
        evaluate_gem_optical_metrics_with_tone_finished_core, evaluate_screening_metrics_finished,
        evaluate_screening_metrics_with_tone_finished,
    },
    geometry::{GpuFacetPlane, StoneGeometry},
    observation::Observation,
    optics::{
        materials::GemMaterial,
        raytracer::{EnvironmentSource, LightingPreset, camera::FACE_UP_PITCH},
    },
};

pub(super) mod tilt_mean;
use tilt_mean::components_from_profiles;

// The grading standard is defined once, in `pleochroma::color::metrics`, which this crate and a
// render server both depend on: the light pose every fixed-pose measurement uses, the grading
// preset and the environment every tilt curve is scored under. Every rating of this module is
// under that environment; a `tone_lighting` moves the face-up tone alone.
pub use pleochroma::color::metrics::{
    CANONICAL_LIGHT_PITCH, CANONICAL_LIGHT_YAW, CANONICAL_LIGHTING_PRESET, canonical_environment,
};

/// User-visible, user-adjustable weights for [`ObjectiveComponents`].
///
/// There is no single correct trade-off between a brilliant, wide-open stone (low
/// windowing) and one that holds its light at odd angles (low extinction, strong tilt
/// performance). All three default to `1.0` (equal weight); [`ObjectiveWeights::score`]
/// normalizes by their sum, so scaling all three by the same factor is a no-op and
/// only their RELATIVE sizes matter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObjectiveWeights {
    /// Weight on `windowing_pct` (lower is better -- light leaking straight through the
    /// pavilion instead of returning to the eye).
    pub windowing: f32,
    /// Weight on `extinction_pct` (lower is better -- light trapped/absorbed instead of
    /// returned).
    pub extinction: f32,
    /// Weight on `100.0 - tilt_brilliance_pct` (so a HIGHER `tilt_brilliance_pct`
    /// always reduces the score).
    pub tilt_brilliance: f32,
    /// Weight on a candidate's yield loss (`100.0 -` the volumetric yield percentage; see
    /// [`Self::score_with_yield`]). Defaults to `0.0`, which leaves the score exactly as
    /// [`Self::score`] computes it.
    pub yield_weight: f32,
    /// Weight on the face-up tone loss ([`ToneGoal::loss_pct`] of the stone's [`FaceUpTone`]
    /// at the table-up pose, `0` to `100`, lower is better). `0.0` (the default) switches the
    /// term off: the search loop measures no tone (see [`Self::score_with_tone`]).
    pub tone_weight: f32,
    /// Which way the tone term pulls: lighter or deeper. Only read when
    /// [`Self::tone_weight`] is positive.
    pub tone_goal: ToneGoal,
}

/// Which way the face-up tone term of the objective pulls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToneGoal {
    /// A lighter stone face-up: the loss is `100 - L*`.
    #[default]
    Lighter,
    /// A stronger colour face-up: the loss is `100 - C*` (chroma capped at 100).
    Deeper,
}

impl ToneGoal {
    /// The loss (`0` to `100`, lower is better) of `tone` for this goal.
    #[must_use]
    pub fn loss_pct(self, tone: &FaceUpTone) -> f32 {
        let figure = match self {
            Self::Lighter => tone.l_star,
            Self::Deeper => tone.chroma,
        };
        if figure.is_nan() {
            return 100.0;
        }
        100.0 - figure.clamp(0.0, 100.0)
    }

    /// `true` when `after` has not moved against this goal relative to `before`
    /// (`Lighter`: `L*` did not drop; `Deeper`: `C*` did not drop), within a `1e-3`
    /// tolerance. A NaN figure on either side fails the gate.
    #[must_use]
    pub fn not_worse(self, before: &FaceUpTone, after: &FaceUpTone) -> bool {
        let (b, a) = match self {
            Self::Lighter => (before.l_star, after.l_star),
            Self::Deeper => (before.chroma, after.chroma),
        };
        a >= b - 1e-3
    }

    /// A lower-case word for a sentence.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Lighter => "lighter",
            Self::Deeper => "deeper",
        }
    }
}

impl Default for ObjectiveWeights {
    fn default() -> Self {
        Self {
            windowing: 1.0,
            extinction: 1.0,
            tilt_brilliance: 1.0,
            yield_weight: 0.0,
            tone_weight: 0.0,
            tone_goal: ToneGoal::Lighter,
        }
    }
}

/// The largest weight a score reads. A sum of five of these stays finite in `f32`.
const MAX_WEIGHT: f32 = f32::MAX / 8.0;

/// A weight as the scores read it: `0.0` for a negative or non-finite weight, at most
/// [`MAX_WEIGHT`] otherwise.
const fn sane_weight(weight: f32) -> f32 {
    if !weight.is_finite() || weight <= 0.0 {
        0.0
    } else if weight > MAX_WEIGHT {
        MAX_WEIGHT
    } else {
        weight
    }
}

/// Keep the numerator finite too. At most five terms each multiply a weight by
/// at most 100. Scale the entire vector by an exact power of two only when that
/// sum risks overflow, preserving the capped ratios and ordinary score bits.
fn score_weights<const N: usize>(weights: [f32; N]) -> [f32; N] {
    let weights = weights.map(sane_weight);
    if weights.iter().any(|&weight| weight > f32::MAX / 512.0) {
        weights.map(|weight| weight / 128.0)
    } else {
        weights
    }
}

impl ObjectiveWeights {
    /// Combines `components` into a single 0-100 loss (LOWER is better, matching
    /// every `_pct` field's polarity after `tilt_brilliance_pct` is flipped to a
    /// loss). This is the internal figure; what a person reads is
    /// [`display_score`] of it. Each weight is first made sane (a negative or non-finite
    /// weight counts as zero, an absurdly large one is capped), then the weights are
    /// normalized by their own sum so that, for components in `[0, 100]`, `score` stays in
    /// `[0, 100]` regardless of the absolute weight values a user picks. Falls back to equal
    /// weighting when the sum is at most `1e-6`, rather than dividing by zero.
    ///
    /// Purely optical: ignores [`Self::yield_weight`] even when it is non-zero. Use
    /// [`Self::score_with_yield`] or [`Self::score_with_tone`] to include the other terms.
    #[must_use]
    pub fn score(&self, components: &ObjectiveComponents) -> f32 {
        let weights = score_weights([self.windowing, self.extinction, self.tilt_brilliance]);
        let sum: f32 = weights.iter().sum();
        let (w_win, w_ext, w_tilt) = if sum > 1e-6 {
            weights.into()
        } else {
            (1.0, 1.0, 1.0)
        };
        let norm = (w_win + w_ext + w_tilt).max(1e-6);
        let weighted = w_ext.mul_add(components.extinction_pct, w_win * components.windowing_pct);
        w_tilt.mul_add(100.0 - components.tilt_brilliance_pct, weighted) / norm
    }

    /// [`Self::score`], extended with a yield term: `yield_loss_pct` (`0.0` to
    /// `100.0`, LOWER is better -- `100.0` minus the design's own
    /// [`crate::yield_metrics::volumetric_yield`] percentage, i.e. how much of the
    /// preform is being thrown away) is blended in at [`Self::yield_weight`],
    /// alongside the three optical weights, all normalized by their combined sum.
    ///
    /// With `yield_weight == 0.0` (the default) this is exactly [`Self::score`]: a
    /// zero-weight term changes neither the normalizing sum nor the weighted numerator.
    #[must_use]
    pub fn score_with_yield(&self, components: &ObjectiveComponents, yield_loss_pct: f32) -> f32 {
        let weights = score_weights([
            self.windowing,
            self.extinction,
            self.tilt_brilliance,
            self.yield_weight,
        ]);
        let sum: f32 = weights.iter().sum();
        let (w_win, w_ext, w_tilt, w_yield) = if sum > 1e-6 {
            weights.into()
        } else {
            (1.0, 1.0, 1.0, 0.0)
        };
        let norm = (w_win + w_ext + w_tilt + w_yield).max(1e-6);
        let weighted = w_ext.mul_add(components.extinction_pct, w_win * components.windowing_pct);
        let weighted = w_tilt.mul_add(100.0 - components.tilt_brilliance_pct, weighted);
        w_yield.mul_add(yield_loss_pct, weighted) / norm
    }

    /// [`Self::score_with_yield`], extended with the face-up tone term: `tone_loss_pct`
    /// (`0` to `100`, lower is better, see [`ToneGoal::loss_pct`]) is blended in at
    /// [`Self::tone_weight`] and counted in the normalising sum.
    ///
    /// With `tone_weight == 0.0` and a finite `tone_loss_pct` this equals
    /// [`Self::score_with_yield`] bit for bit (`0.0.mul_add(x, y)` is exactly `y` and the
    /// extra `+ 0.0` in the sum is exact), so a caller with the default weights may pass
    /// `0.0` and skip the measurement.
    #[must_use]
    pub fn score_with_tone(
        &self,
        components: &ObjectiveComponents,
        yield_loss_pct: f32,
        tone_loss_pct: f32,
    ) -> f32 {
        let weights = score_weights([
            self.windowing,
            self.extinction,
            self.tilt_brilliance,
            self.yield_weight,
            self.tone_weight,
        ]);
        let sum: f32 = weights.iter().sum();
        let (w_win, w_ext, w_tilt, w_yield, w_tone) = if sum > 1e-6 {
            weights.into()
        } else {
            (1.0, 1.0, 1.0, 0.0, 0.0)
        };
        let norm = (w_win + w_ext + w_tilt + w_yield + w_tone).max(1e-6);
        let weighted = w_ext.mul_add(components.extinction_pct, w_win * components.windowing_pct);
        let weighted = w_tilt.mul_add(100.0 - components.tilt_brilliance_pct, weighted);
        let weighted = w_yield.mul_add(yield_loss_pct, weighted);
        w_tone.mul_add(tone_loss_pct, weighted) / norm
    }

    /// The weighted loss a pattern term is added to. With no weight above zero and a pattern term
    /// this is `0.0`: the pattern alone decides. In every other case it is
    /// [`Self::score_with_tone`], bit for bit.
    #[must_use]
    pub(super) fn loss_beside_pattern(
        &self,
        has_pattern: bool,
        components: &ObjectiveComponents,
        yield_loss_pct: f32,
        tone_loss_pct: f32,
    ) -> f32 {
        if has_pattern && !self.has_a_weight() {
            0.0
        } else {
            self.score_with_tone(components, yield_loss_pct, tone_loss_pct)
        }
    }

    /// Whether a weight counts: the sane sum is above the `1e-6` under which
    /// [`Self::score_with_tone`] falls back to equal weights.
    fn has_a_weight(&self) -> bool {
        let weights = score_weights([
            self.windowing,
            self.extinction,
            self.tilt_brilliance,
            self.yield_weight,
            self.tone_weight,
        ]);
        weights.iter().sum::<f32>() > 1e-6
    }
}

/// The score a person reads: `100 - loss`, from 0 (worst) to 100 (best), HIGHER is better.
///
/// `loss` is what [`ObjectiveWeights::score`] (or its yield and tone variants) returns, the
/// internal figure the optimizer minimises. A look penalty can push the loss above `100.0`,
/// so the result is clamped to `0.0..=100.0`. Display only: never feed the result back into a
/// search, a ranking or a verdict, which all keep comparing the loss. `NaN` passes through.
#[must_use]
pub const fn display_score(loss: f32) -> f32 {
    (100.0 - loss).clamp(0.0, 100.0)
}

/// The individual optical measurements [`evaluate_objective`] reports, BEFORE they are
/// weighted into a single score.
///
/// Reported next to the blended [`ObjectiveWeights::score`], so a trade-off between them
/// stays visible.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObjectiveComponents {
    /// Percentage of the stone that windows.
    pub windowing_pct: f32,
    /// Percentage of the stone that extinguishes.
    pub extinction_pct: f32,
    /// Mean `brilliance_pct` across the sample points [`ObjectiveFidelity`] evaluates, the
    /// tilts of `Full` weighted by the squared cosine of the tilt (HIGHER is better -- unlike the other two fields, this is not itself a loss;
    /// [`ObjectiveWeights::score`] flips its polarity).
    pub tilt_brilliance_pct: f32,
}

/// How thoroughly [`evaluate_objective`] samples a design's tilt behavior. The parent
/// module's "Cost" section explains the split.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectiveFidelity {
    /// The screening fidelity: a single canonical pose (table-up, `cam_yaw = 0`) on the coarser
    /// screening grid ([`SCREEN_GRID`](pleochroma::color::metrics::SCREEN_GRID)), one call that
    /// skips the Fire and scintillation tracing this objective never reads. It carries NO tilt
    /// information (a stone can look perfect table-up and window badly at 30 degrees), which
    /// is traded away so a search can afford more candidates. Intended for
    /// [`super::optimize_design`]'s inner search loop only, never for the report shown to
    /// the user.
    Fast,
    /// The final fidelity: the full 4-axis, 181-point `-90..=90` degree tilt sweep on the
    /// face-up grid, the same curve the Tilt Performance dialog and the catalogue's performance
    /// filters use. `windowing_pct`/`extinction_pct`/`tilt_brilliance_pct` are each the mean
    /// over the tilts of the four axes, each tilt weighted by `cos^2(t)`
    /// ([`tilt_mean::tilt_weight`]). It costs far more than `Fast`; see the module's "Cost"
    /// section.
    Full,
}

/// Converts a [`crate::design::Design`]'s own half-space plane representation
/// (`Design::planes_from_solved`'s `(DVec3, f64)`, `n . x <= m`) to the
/// `GpuFacetPlane` representation `pleochroma::color::metrics` takes, inverting
/// exactly the sign convention `GpuFacetPlane::to_halfspace_f64` documents on
/// itself -- `d = -m` here recovers the same plane, narrowed to `f32` for the
/// raytracer.
///
/// All or none: a plane the typed entry refuses (a zero or non-finite
/// normal, an offset beyond `f32`) gives the empty list, the stone with no geometry that
/// every scorer already reads as "no measurement". Dropping one plane would score a different
/// stone.
pub fn to_gpu_planes(planes: &[(DVec3, f64)]) -> Vec<GpuFacetPlane> {
    planes
        .iter()
        .map(|&(n, m)| GpuFacetPlane::try_new(n.as_vec3(), pleochroma::cast::f64_to_f32(-m)).ok())
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

/// Measures a solved design's optical performance at the requested [`ObjectiveFidelity`].
///
/// Takes plane geometry directly (not a [`crate::design::Design`]) so a caller that
/// already solved and meshed a candidate never pays for a second solve just to
/// score it -- the same "already-solved" convention
/// [`crate::manufacturability::check_manufacturability`] uses.
///
/// Rated under the standard ([`canonical_environment`]). `None` when `planes` is empty: with no
/// stone the tracer reports stand-in figures that are not measurements, and they would read as a
/// real, poor stone.
#[must_use]
pub fn evaluate_objective(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    fidelity: ObjectiveFidelity,
) -> Option<ObjectiveComponents> {
    if planes.is_empty() {
        return None;
    }
    Some(evaluate_objective_finished(
        FinishedStone::polished(StoneGeometry::planes_only(planes)),
        material,
        fidelity,
    ))
}

/// [`evaluate_objective_finished_threaded`] plus the face-up tone ([`FaceUpTone`]).
///
/// The components are rated under the standard and are bit-identical to
/// [`evaluate_objective_finished_threaded`]'s whatever `tone_lighting` is. The tone is always
/// the table-up pose (`cam_yaw` 0, pitch 90 degrees) at both fidelities, under
/// `tone_lighting`'s own light and white point (a UV lamp falls back to D65). Under the
/// standard's preset one trace serves both at `Fast`. Under another preset `Fast` traces the
/// screening pose twice, once for the rating and once for the tone. `Full` runs the tilt sweep
/// for the components and one table-up trace for the tone under every preset.
///
/// `max_threads` caps the `Full` sweep (`None` = the machine, `Some(1)` = serial on the
/// calling thread), for a caller that already runs several evaluations side by side (a training
/// run's environments) and must keep its threads times the sweep's inside the core count.
/// `Fast` is one pose and ignores the cap. Bit-identical to the uncapped call: the cap only
/// changes how the sweep's poses are spread over threads.
///
/// The stone may carry concave tools (grooves and dimples: the tracer cuts them out of the
/// planes, so the figures describe the stone the cutter holds) and facet finishes (a frosted
/// facet scatters the traced light the way the render does). Without tools and without a
/// frosted facet this is the polished planes-only measurement, bit for bit.
///
/// The tone is an [`Observation`]: unavailable (no value) where it could not be taken (no
/// geometry, or an invalid lighting spectrum), never a black swatch.
#[must_use]
pub fn evaluate_objective_with_observed_tone_finished_threaded(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    fidelity: ObjectiveFidelity,
    tone_lighting: LightingPreset,
    max_threads: Option<usize>,
) -> (ObjectiveComponents, Observation<FaceUpTone>) {
    // The tone pose and the rating score one stone: its outline is measured once.
    let own = stone
        .outline()
        .is_none()
        .then(|| StoneOutline::measure(stone.geometry().planes));
    let stone = own
        .as_ref()
        .map_or(stone, |outline| stone.with_outline(outline));
    let (screened, tone) = trace_tone_pose(stone, material, fidelity, tone_lighting);
    let components = screened.unwrap_or_else(|| {
        evaluate_objective_finished_threaded(stone, material, ObjectiveFidelity::Full, max_threads)
    });
    (components, tone)
}

/// The face-up tone under `tone_lighting` and, at `Fast`, the components of the table-up pose
/// under the standard (`None` at `Full`, whose components are the tilt sweep's).
fn trace_tone_pose(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    fidelity: ObjectiveFidelity,
    tone_lighting: LightingPreset,
) -> (Option<ObjectiveComponents>, Observation<FaceUpTone>) {
    let lit = tone_lighting.studio(1.0, CANONICAL_LIGHT_YAW, CANONICAL_LIGHT_PITCH);
    let (pose, tone) = trace_face_up_with_tone(stone, material, lit, fidelity);
    let screened = (fidelity == ObjectiveFidelity::Fast).then(|| {
        if tone_lighting == CANONICAL_LIGHTING_PRESET {
            pose_components(&pose)
        } else {
            evaluate_objective_finished_threaded(stone, material, ObjectiveFidelity::Fast, None)
        }
    });
    (screened, tone)
}

/// The table-up trace that yields a pose's figures and its face-up tone together, on the grid of
/// `fidelity`: the screening grid at `Fast`, the face-up grid at `Full`.
///
/// Both paths skip Fire and scintillation, which this objective never reads.
fn trace_face_up_with_tone(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    fidelity: ObjectiveFidelity,
) -> (GemOpticalMetrics, Observation<FaceUpTone>) {
    #[cfg(test)]
    tone_traces::bump();
    let pitch = FACE_UP_PITCH;
    match fidelity {
        ObjectiveFidelity::Fast => {
            evaluate_screening_metrics_with_tone_finished(stone, material, 0.0, pitch, environment)
        }
        ObjectiveFidelity::Full => evaluate_gem_optical_metrics_with_tone_finished_core(
            stone,
            material,
            0.0,
            pitch,
            environment,
        ),
    }
}

/// The components of one traced pose.
///
/// A stone with no geometry has no reading: the tracer's placeholder figures are no
/// measurement, so the components are the empty-sweep zeros of [`components_from_profiles`].
fn pose_components(m: &GemOpticalMetrics) -> ObjectiveComponents {
    if m.measured {
        ObjectiveComponents {
            windowing_pct: m.windowing_pct,
            extinction_pct: m.extinction_pct,
            tilt_brilliance_pct: m.brilliance_pct,
        }
    } else {
        components_from_profiles(&[])
    }
}

/// [`evaluate_objective`] for a stone that may carry concave tools and facet finishes.
///
/// This is what the optimizer, Retarget and the angle sweep score once the design is frosted:
/// the tools are cut out of the planes, and the frosted facets and the frosted girdle scatter
/// light as they do in the render, so the figures describe the stone the Compare window draws.
/// Without a tool and without a frosted facet in `stone.finishes` it is the polished
/// planes-only call, bit for bit.
#[must_use]
pub fn evaluate_objective_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    fidelity: ObjectiveFidelity,
) -> ObjectiveComponents {
    evaluate_objective_finished_threaded(stone, material, fidelity, None)
}

/// [`evaluate_objective_finished`] with the `Full` sweep capped at `max_threads`
/// (`None` = the machine, `Some(1)` = serial). `Fast` is one pose and ignores the cap.
#[must_use]
pub fn evaluate_objective_finished_threaded(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    fidelity: ObjectiveFidelity,
    max_threads: Option<usize>,
) -> ObjectiveComponents {
    match fidelity {
        ObjectiveFidelity::Fast => {
            let m = evaluate_screening_metrics_finished(
                stone,
                material,
                0.0,
                FACE_UP_PITCH,
                canonical_environment(),
            );
            pose_components(&m)
        }
        ObjectiveFidelity::Full => {
            #[cfg(test)]
            full_sweep_runs::bump();
            // One batch of all 721 poses; the axes come back in `PROFILE_AZIMUTHS_DEG` order.
            components_from_profiles(&evaluate_all_axes_profiles_finished_threaded(
                stone,
                material,
                max_threads,
            ))
        }
    }
}

/// [`evaluate_objective_finished_threaded`] that stops when `cancel` answers `true`.
///
/// `Full` runs the gated sweep ([`evaluate_all_axes_profiles_stepped_finished_threaded`], which
/// asks `cancel` a few poses per worker ahead of the work) and returns `None` as soon as it
/// stopped, discarding the partial sweep; when `cancel` never answers `true` the figures are
/// bit-identical to the ungated call's (the same profiles, summed in the same order). `Fast`
/// is one pose and not cancellable: it always returns `Some`.
///
/// # Errors
///
/// [`WorkerSpawnError`] when a pose worker thread could not be started: no pose ran, which is
/// not a cancel.
pub(super) fn evaluate_objective_finished_cancellable(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    fidelity: ObjectiveFidelity,
    max_threads: Option<usize>,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<ObjectiveComponents>, WorkerSpawnError> {
    match fidelity {
        ObjectiveFidelity::Fast => Ok(Some(evaluate_objective_finished_threaded(
            stone,
            material,
            fidelity,
            max_threads,
        ))),
        ObjectiveFidelity::Full => {
            #[cfg(test)]
            full_sweep_runs::bump();
            let Some(profiles) = evaluate_all_axes_profiles_stepped_finished_threaded(
                stone,
                material,
                max_threads,
                &mut |_| !cancel(),
            )?
            else {
                return Ok(None);
            };
            Ok(Some(components_from_profiles(&profiles)))
        }
    }
}

/// [`evaluate_objective_with_observed_tone_finished_threaded`] that stops when `cancel` answers
/// `true` (see [`evaluate_objective_finished_cancellable`]).
///
/// The face-up tone pose is one evaluation and runs first, as in the uncancellable call; a
/// `Full` request that is already cancelled skips it. `None` when the sweep stopped.
///
/// # Errors
///
/// [`WorkerSpawnError`], as [`evaluate_objective_finished_cancellable`].
pub(super) fn evaluate_objective_with_tone_finished_cancellable(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    fidelity: ObjectiveFidelity,
    tone_lighting: LightingPreset,
    max_threads: Option<usize>,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<(ObjectiveComponents, Observation<FaceUpTone>)>, WorkerSpawnError> {
    if fidelity == ObjectiveFidelity::Full && cancel() {
        return Ok(None);
    }
    // The tone pose and the rating score one stone: its outline is measured once.
    let own = stone
        .outline()
        .is_none()
        .then(|| StoneOutline::measure(stone.geometry().planes));
    let stone = own
        .as_ref()
        .map_or(stone, |outline| stone.with_outline(outline));
    let (screened, tone) = trace_tone_pose(stone, material, fidelity, tone_lighting);
    let components = if let Some(components) = screened {
        components
    } else {
        let Some(components) = evaluate_objective_finished_cancellable(
            stone,
            material,
            ObjectiveFidelity::Full,
            max_threads,
            cancel,
        )?
        else {
            return Ok(None);
        };
        components
    };
    Ok(Some((components, tone)))
}

/// How many `Full` sweeps this thread has started: the test-only witness that a cancelled
/// scoring never reached the sweep.
#[cfg(test)]
pub(super) mod full_sweep_runs {
    use std::cell::Cell;

    thread_local! {
        static RUNS: Cell<usize> = const { Cell::new(0) };
    }

    pub(in crate::optimize) fn bump() {
        RUNS.with(|runs| runs.set(runs.get() + 1));
    }

    pub(in crate::optimize) fn count() -> usize {
        RUNS.with(Cell::get)
    }
}

/// How many table-up tone traces this thread has run: the test-only witness that a scoring
/// did or did not trace the tone.
#[cfg(test)]
pub(super) mod tone_traces {
    use std::cell::Cell;

    thread_local! {
        static RUNS: Cell<usize> = const { Cell::new(0) };
    }

    pub(in crate::optimize) fn bump() {
        RUNS.with(|runs| runs.set(runs.get() + 1));
    }

    pub(in crate::optimize) fn count() -> usize {
        RUNS.with(Cell::get)
    }
}

#[cfg(test)]
mod cancel_tests;
#[cfg(test)]
mod diagnostics_tests;
#[cfg(test)]
mod tone_work_tests;
#[cfg(test)]
mod weighting_tests;

#[cfg(test)]
mod gpu_plane_tests {
    use super::to_gpu_planes;
    use glam::DVec3;

    /// A degenerate plane makes the whole conversion empty instead of
    /// handing the tracer a plane with a NaN normal.
    #[test]
    fn a_degenerate_plane_gives_no_geometry_not_a_nan_plane() {
        let good = (DVec3::Y, 1.0);
        assert_eq!(to_gpu_planes(&[good]).len(), 1);
        assert_eq!(to_gpu_planes(&[good, (DVec3::ZERO, 1.0)]).len(), 0);
        assert_eq!(
            to_gpu_planes(&[good, (DVec3::new(f64::NAN, 0.0, 0.0), 1.0)]).len(),
            0
        );
        assert_eq!(to_gpu_planes(&[good, (DVec3::Y, f64::INFINITY)]).len(), 0);
    }
}

#[cfg(test)]
mod canonical_environment_tests {
    use super::{
        CANONICAL_LIGHT_PITCH, CANONICAL_LIGHT_YAW, CANONICAL_LIGHTING_PRESET,
        canonical_environment,
    };
    use pleochroma::optics::raytracer::{DEFAULT_HEAD_SHADOW_DEG, EnvironmentSource};

    /// Every tilt curve is scored under this one standard: the grading preset at the canonical
    /// light pose, exposure 1 and the default 16-degree head shadow.
    #[test]
    fn the_tilt_standard_is_the_grading_preset_with_the_default_head_shadow() {
        let environment = canonical_environment();
        let EnvironmentSource::Studio {
            preset,
            exposure,
            light_yaw,
            light_pitch,
            head_shadow_deg,
            ..
        } = environment
        else {
            panic!("the tilt standard is a studio preset, not an HDR map");
        };
        assert_eq!(preset, CANONICAL_LIGHTING_PRESET);
        assert_eq!(exposure.to_bits(), 1.0f32.to_bits());
        assert_eq!(light_yaw.to_bits(), CANONICAL_LIGHT_YAW.to_bits());
        assert_eq!(light_pitch.to_bits(), CANONICAL_LIGHT_PITCH.to_bits());
        assert_eq!(head_shadow_deg.to_bits(), DEFAULT_HEAD_SHADOW_DEG.to_bits());
        assert_eq!(DEFAULT_HEAD_SHADOW_DEG.to_bits(), 16.0f32.to_bits());
    }
}
