//! The forward path tracer of the rig.
//!
//! For every working pixel of every view it traces paths through the scanned mesh once and
//! stores them as absorption-free records, so any candidate absorption is evaluated afterwards
//! as a sum of exponentials ([`evaluate`], [`for_each_pixel_jacobian`]) without tracing again.
//!
//! # Pipeline
//!
//! 1. [`trace_rig`] takes a [`ForwardInput`]: the mesh and its alignment in the rig, the
//!    [`ColourRig`](super::ColourRig) (cameras, indices, [`RigLighting`]), the [`SurfaceMap`]
//!    (polished or frosted per triangle), the [`StoneIndex`], optional zones, inclusion shells,
//!    the camera response and backlight spectrum, and per view a [`ViewTraceInput`] (its working
//!    grid and pixel mask).
//! 2. Per pixel, `samples` camera rays over the pixel's footprint x `bins` wavelength bins are
//!    traced (low-discrepancy positions, counter-based random numbers, see `rng`). Adaptive
//!    passes add samples to pixels whose Monte-Carlo error exceeds the target.
//! 3. The result is compressed per (pixel, bin) to at most `max_records` records and stored in
//!    [`ForwardRecords`]; optionally in a disk cache keyed by everything the records depend on.
//!
//! # Conventions
//!
//! - The mesh frame is millimetres, as in `locate`; zone geometry is in the mesh frame.
//! - A pixel's prediction is the camera RGB of the stone **relative to the empty backlit rig**
//!   (the transmittance images): the light at an exit is the white-frame level there
//!   divided by the level at the pixel the camera ray started from.
//! - Paths whose throughput is lost (depth limit, invalid microfacet sample, damaged mesh) are
//!   not renormalised; their share is in [`PixelLoss`]. Paths removed because they pass an
//!   inclusion are renormalised away, and the pixel is dropped above `inclusion_limit`.
//! - Birefringence is ignored (ordinary index); radiance scaling by `n^2` at the interfaces is
//!   omitted because paths start and end in the same medium.
//!
//! # Memory
//!
//! Per view: `pixels * (1 + 2 + 4 * 4 + 16 + 4 * traced_bins)` bytes of per-pixel data plus
//! `4 * (n_zones + 1)` bytes per record (the lengths of the zones in use and the weight, stored
//! flat: 8 bytes for a uniform stone, 12 for a bicolor one, 24 for four shaped zones), plus
//! 3 bytes per record of color codes when the panel is not grey (see "Light model"; a view with
//! a grey light stores none). The number of records is at most
//! `pixels * traced_bins * max_records`; polished pixels need 1 to 3
//! records per bin, frosted ones use the budget. Dispersion is **not** traced by default
//! ([`ForwardOptions::trace_dispersion`]): corundum's index changes by 0.018 over the visible,
//! which moves a 10 mm leg by 0.02 mm, far below the compression tolerance, so one bin at the
//! d-line index is the right default and divides records and trace time by `bins`. For 8 views
//! of 60 000 pixels, 16 records and a uniform stone, one bin, that is at most 61 MB of records
//! with a grey light and 84 MB with a colored one (11 bytes per record);
//! tracing 8 bins with four zones is the 1.5 GB worst case (1.7 GB colored). The assembly of a
//! view holds the views' chunk outputs and the view's record store at the same time (about twice
//! the view's records at the peak), views being assembled one after the other. Records are kept
//! per view, so a caller short of memory traces a subset of views per call and keeps what it
//! needs.
//!
//! # Spectral quadrature
//!
//! The spectral integral is a composite midpoint rule over `bins * spectral_sub` evaluation
//! points, `h` nm apart. Its error has two parts, neither being the `h^2 * integral |f''|`
//! of the textbook bound:
//!
//! - the Euler-Maclaurin end term `(h^2 / 24) [f'(b) - f'(a)]`, which depends on the slope of the
//!   integrand at the two ends of the range only. It vanishes for a band that lies inside the
//!   range (the slope is zero there), and for a band cut by a range edge it is tiny: a 390 nm
//!   absorber of optical depth 1.6 and width 23 nm at the 400 nm edge, whose transmittance slope
//!   there is 0.0063 per nm, gives `(h^2 / 24) * 0.0063 / 300` = 0.009 percent at `h` = 10 nm;
//! - the aliasing of the integrand's spectrum, `2 exp(-2 pi^2 sigma_nm^2 / h^2)` times the depth
//!   of the dip, for a Gaussian band of width `sigma_nm`. It falls off faster than any power of
//!   `h`: at the default 4.7 nm spacing a 10 nm band is `2 e^-90`, and at 10 nm spacing a 23 nm
//!   band is `2 e^-104`: nil.
//!
//! So any smooth absorption band is integrated exactly at the default 8 points per bin. The
//! default stays at 8 because the camera and backlight curves are not band-limited and the
//! records are shared by all evaluation points of a traced bin, so a finer quadrature costs
//! nothing in the trace (4 times in `evaluate`). The quadrature does not explain a bias between
//! the tracer and another implementation.
//!
//! # Light model
//!
//! The exit-light ratio is kept per color channel: the white frame stores three levels
//! per cell ([`WhiteFrame::from_corrected`] divides channel by channel), and an exit ray's light
//! is `level_c(exit point) / level_c(own pixel)` for each channel `c`, as the transmittance images
//! divide. An edge-lit LED panel is bluer at its edges, which a grey ratio would turn into a
//! per-channel bias of the order of its chromaticity gradient.
//!
//! Carrying three ratios per record would cost 12 more bytes in `f32`. A record instead stores
//! its weight as before, the channel mean of the light ratio, and **three one-byte codes** for the
//! factor by which each channel departs from that mean (`PathRecord::chroma`):
//!
//! - The factors are log-spaced over `1 / 1.5 ..= 1.5` in 255 codes, `1.5^((code - 127) / 127)`;
//!   code 127 is exactly 1. Neighbouring factors differ by 0.32 percent, so a stored factor is
//!   within **0.16 percent** of the traced one (`CHROMA_MAX_REL_ERROR`). The quantisation is a
//!   pure function of the record, so the result is bitwise the same for any thread count.
//! - A channel outside that range (the exit light more than 1.5 times, or less than 1/1.5 of
//!   the channel mean, as the own pixel's color) is clamped to it and the exit is **flagged**
//!   like light from a place the camera never saw, so such pixels are counted towards
//!   `flagged_limit` instead of being silently biased. A real panel varies by tens of percent
//!   at most.
//! - Compression keeps the weight of every channel: a cluster's factors are the
//!   weight-averaged factors of its members.
//! - A view whose codes are all 127 (a grey panel, the uniform surround, a frame whose color
//!   varies by less than the quantisation) stores none and evaluates with exactly the arithmetic
//!   of the grey model, so a grey panel costs nothing extra. A colored one costs 3 bytes per
//!   record, 8 to 11 bytes for a uniform stone.
//!
//! The Monte-Carlo statistics (`mc_mean`, `mc_mean_clear` and their variances) and the
//! convergence test are about the scalar weight, i.e. the channel mean of the light: for a
//! colored panel the clear prediction of channel `c` is `mc_mean_clear` times the record-weighted
//! mean factor of that channel, which differs from 1 by the panel's color change. Every stored
//! factor lies in the codec range `1 / 1.5 ..= 1.5`, so the mean does too (a hard bound, not a
//! measured one); a real panel changes it by a few percent. The solver uses them only to weight
//! pixels.
//!
//! # Cost estimate (not measured)
//!
//! About `views * pixels * samples * traced_bins` paths, each 2 to 6 BVH queries (about 0.3 to
//! 1 microsecond each on a mesh of some 10 000 triangles) plus the Fresnel and microfacet
//! arithmetic: 8 views x 60 000 pixels x 256 samples x 8 bins is 1e9 paths, about 15 to 45
//! core-minutes, i.e. 1 to 3 minutes on 16 cores for a frosted rough with `trace_dispersion`;
//! by default (one bin) 8 times less. Compression adds roughly 10 to 30 percent.

mod assemble;
pub mod cache;
mod compress;
mod evaluate;
mod lighting;
mod parallel;
mod records;
pub mod rng;
mod surface;
mod trace;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_rig;
#[cfg(test)]
mod tests_more;

use std::{fmt, path::Path, sync::atomic::AtomicBool};

use pleochroma::{
    cast::f64_to_f32,
    optics::{
        dispersion::DispersionModel,
        materials::GemMaterial,
        zoning::{MAX_ZONES, ZoneKernel, ZonedAbsorption, ZoningError},
    },
};

pub use evaluate::{
    FoldPlan, PixelJacobian, SpectralModel, ViewPrediction, evaluate, fold_pixel_jacobian,
    for_each_pixel_jacobian, for_each_pixel_jacobian_in_view,
};
pub use lighting::{ExitLight, LightModel, PanelGeom, RigLighting, WhiteFrame};
pub use records::{
    CHROMA_LIMIT, CHROMA_MAX_CODE, CHROMA_MAX_REL_ERROR, CHROMA_NEUTRAL, CacheStatus, EvalPoint,
    ForwardRecords, ForwardStats, LENGTHS, PathRecord, PixelLoss, RecordSlice, SpectralSetup,
    ViewRecords, chroma_decode, chroma_encode, chroma_in_range, status,
};
pub use surface::{MIN_ROUGHNESS, SurfaceClass, SurfaceMap};

use super::ColourRig;
use crate::rough_plan::{
    camera_spectral::{BacklightSpectrum, CameraResponse},
    locate::{InclusionShell, RigError, Rigid, Scene},
    photometry::{PhotometryError, PixelMask, WorkingGrid, flag},
    shape::{MeshError, RoughMesh},
};
use assemble::{ChunkOut, assemble_views, plan_chunks, trace_chunk};
use parallel::run_indexed;
use trace::{TraceCtx, view_frames};

/// Why a trace could not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForwardError {
    /// The cancel flag was raised.
    Cancelled,
    /// No view was asked for.
    NoViews,
    /// The rig profile is unusable.
    BadRig(RigError),
    /// This view (index into the request) does not exist in the rig, or its grid or mask does
    /// not fit.
    BadView(usize),
    /// An option is out of range.
    BadOptions(&'static str),
    /// The zones do not validate.
    BadZoning(ZoningError),
    /// This inclusion shell (0-based) is not a closed mesh.
    BadInclusion(usize, MeshError),
    /// The light model is unusable.
    BadLighting(String),
    /// The camera response or backlight has no signal in the wavelength range.
    BadSpectrum(String),
    /// A photometry error while building a white frame.
    Photometry(PhotometryError),
    /// The assembled records broke an invariant (a bug, not bad input): the message names the
    /// view (index into the request) and the invariant.
    Internal(String),
}

impl fmt::Display for ForwardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => write!(f, "the trace was cancelled"),
            Self::NoViews => write!(f, "no view to trace"),
            Self::BadRig(e) => write!(f, "{e}"),
            Self::BadView(i) => write!(
                f,
                "view {} of the request does not fit the rig, its grid or its mask",
                i + 1
            ),
            Self::BadOptions(what) => write!(f, "invalid option: {what}"),
            Self::BadZoning(e) => write!(f, "{e}"),
            Self::BadInclusion(i, e) => write!(f, "inclusion {}: {e}", i + 1),
            Self::BadLighting(what) | Self::BadSpectrum(what) => write!(f, "{what}"),
            Self::Photometry(e) => write!(f, "{e}"),
            Self::Internal(what) => write!(f, "internal error in the forward trace: {what}"),
        }
    }
}

impl std::error::Error for ForwardError {}

/// The refractive index of the stone as a function of wavelength.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StoneIndex {
    /// The rig profile's stone index at every wavelength (no dispersion): the paths do not
    /// depend on the wavelength, so one set of records serves all bins.
    Rig,
    /// This constant index, for previews.
    Constant(f64),
    /// A dispersion curve: the rough's chosen host material (see [`StoneIndex::from_material`]).
    /// The ordinary index of a birefringent host. Traced at the d-line index in one shared bin,
    /// or at every wavelength bin with [`ForwardOptions::trace_dispersion`].
    Dispersion(DispersionModel),
}

impl StoneIndex {
    /// The dispersion of `material`.
    #[must_use]
    pub const fn from_material(material: &GemMaterial) -> Self {
        Self::Dispersion(material.dispersion)
    }

    /// Whether the paths depend on the wavelength.
    #[must_use]
    pub const fn is_dispersive(&self) -> bool {
        matches!(self, Self::Dispersion(_))
    }

    /// The index at `lambda_nm`; `rig_n` is the profile's stone index.
    #[must_use]
    pub fn n_at(&self, rig_n: f64, lambda_nm: f64) -> f64 {
        match self {
            Self::Rig => rig_n,
            Self::Constant(n) => *n,
            // The dispersion model takes f32 wavelengths; 380..780 nm is exact enough.
            Self::Dispersion(model) => f64::from(model.evaluate(f64_to_f32(lambda_nm))).max(1.0),
        }
    }
}

/// Settings of a trace. The fields that change the records are part of the cache key.
#[derive(Debug, Clone, PartialEq)]
pub struct ForwardOptions {
    /// Camera-ray samples per pixel in the first pass (default 256).
    pub samples: usize,
    /// Wavelength bins (default 8).
    pub bins: usize,
    /// The wavelength range the bins cover, nm (default 400 to 700). The camera response and the
    /// backlight are integrated over this range only (midpoint rule), while a calibrated camera
    /// response is normalised over the whole 380 to 780 nm grid (trapezoid rule): the share of
    /// the response below 400 and above 700 nm is left out of the prediction unless the range is
    /// widened to the grid's.
    pub lambda_range_nm: [f64; 2],
    /// Wavelengths per bin where the absorption is evaluated (default 8, 4.7 nm over 400 to
    /// 700 nm with 8 bins): the paths are traced per bin, the spectral integral is finer. The
    /// midpoint rule's error for a Gaussian band of width `sigma_nm` inside the range is its
    /// aliasing term, `2 exp(-2 pi^2 sigma_nm^2 / h^2)` of the dip (`h` the point spacing, nm):
    /// nil at the default spacing for any band wider than about 4 nm; a band cut by the range
    /// edge adds `(h^2 / 24)` times the slope of the transmittance there (see the module notes).
    pub spectral_sub: usize,
    /// Trace a dispersive stone in every wavelength bin (default false). Off, the paths of a
    /// stone with [`StoneIndex::Dispersion`] are traced once at the d-line index and shared by
    /// all bins; the path-length error is negligible for gems (0.02 mm per 10 mm leg for
    /// corundum) and the records, trace time and cache shrink by `bins`.
    pub trace_dispersion: bool,
    /// The record budget per (pixel, bin) (default 16, at most 255).
    pub max_records: usize,
    /// Surface events per path (default 16).
    pub max_depth: usize,
    /// Adaptive sampling: a pixel gets up to this many times `samples` (default 4; 1 turns it
    /// off).
    pub max_sample_factor: usize,
    /// The relative standard error a pixel must reach (default 0.01); per-pixel targets in
    /// [`ViewTraceInput`] override it.
    pub target_rel_error: f64,
    /// A pixel whose standard error is below this absolute value is converged (default 1e-4).
    /// Both error targets are judged on the clear-stone transmittance (absorption 0).
    pub abs_error: f64,
    /// The absorption (1/mm) that sets the compression tolerance `0.1 / alpha` mm (default 0.3)
    /// and stands in as the reference absorption of a pixel without any exit path. The
    /// Monte-Carlo variance itself is stored at absorption 0 and at each pixel's own reference
    /// absorption (optical depth 1 at its mean path), see [`ViewRecords::mc_variance`].
    pub reference_alpha_per_mm: f64,
    /// A pixel is dropped when more than this share of its exit light is the Lambertian mean
    /// (default 0.05).
    pub flagged_limit: f64,
    /// A pixel is dropped when more than this share of its paths ran through an inclusion
    /// (default 0.3).
    pub inclusion_limit: f64,
    /// Mask flags that exclude a pixel from tracing (default: outside the outline, inclusion,
    /// ghost, holder, user, saturated, below noise).
    pub skip_flags: u8,
    /// The random seed (default 0).
    pub seed: u64,
    /// Worker threads of the trace; 0 means all cores. Does not change the result. It bounds
    /// [`trace_rig`] only: [`evaluate`] always uses all cores.
    pub threads: usize,
    /// Pixels per scheduling chunk. Does not change the result.
    pub chunk_pixels: usize,
}

impl Default for ForwardOptions {
    fn default() -> Self {
        Self {
            samples: 256,
            bins: 8,
            lambda_range_nm: [400.0, 700.0],
            spectral_sub: 8,
            trace_dispersion: false,
            max_records: 16,
            max_depth: 16,
            max_sample_factor: 4,
            target_rel_error: 0.01,
            abs_error: 1e-4,
            reference_alpha_per_mm: 0.3,
            flagged_limit: 0.05,
            inclusion_limit: 0.3,
            skip_flags: flag::OUTSIDE_OUTLINE
                | flag::INCLUSION
                | flag::GHOST
                | flag::HOLDER
                | flag::USER
                | flag::SATURATED
                | flag::BELOW_NOISE,
            seed: 0,
            threads: 0,
            chunk_pixels: 16,
        }
    }
}

impl ForwardOptions {
    fn validate(&self) -> Result<(), ForwardError> {
        let bad = ForwardError::BadOptions;
        if self.samples < 2 {
            return Err(bad("samples must be at least 2"));
        }
        if self.max_sample_factor == 0
            || self.samples.saturating_mul(self.max_sample_factor) > usize::from(u16::MAX)
        {
            return Err(bad("samples times max_sample_factor must be in 1..=65535"));
        }
        if self.bins == 0 || self.bins > 256 {
            return Err(bad("bins must be in 1..=256"));
        }
        if self.spectral_sub == 0 || self.spectral_sub > 16 {
            return Err(bad("spectral_sub must be in 1..=16"));
        }
        if self.max_records == 0 || self.max_records > 255 {
            return Err(bad("max_records must be in 1..=255"));
        }
        if self.max_depth == 0 {
            return Err(bad("max_depth must be at least 1"));
        }
        let [lo, hi] = self.lambda_range_nm;
        if !(lo.is_finite() && hi.is_finite() && lo > 0.0 && hi > lo) {
            return Err(bad("the wavelength range must be increasing and positive"));
        }
        if !(self.reference_alpha_per_mm.is_finite() && self.reference_alpha_per_mm > 0.0) {
            return Err(bad("reference_alpha_per_mm must be positive"));
        }
        let unit = |v: f64| v.is_finite() && (0.0..=1.0).contains(&v);
        if !(unit(self.flagged_limit) && unit(self.inclusion_limit)) {
            return Err(bad("the drop limits must be in 0..=1"));
        }
        if !(self.target_rel_error.is_finite()
            && self.target_rel_error >= 0.0
            && self.abs_error.is_finite()
            && self.abs_error >= 0.0)
        {
            return Err(bad("the error targets must be non-negative"));
        }
        Ok(())
    }
}

/// One view to trace: which rig view, its working grid, and which pixels to skip.
#[derive(Debug, Clone, Copy)]
pub struct ViewTraceInput<'a> {
    /// The index of the view in the rig profile.
    pub view: usize,
    /// The working grid (see `WorkingGrid::fit`).
    pub grid: WorkingGrid,
    /// The pixel mask on the working grid; pixels with any of
    /// [`ForwardOptions::skip_flags`] are not traced.
    pub mask: Option<&'a PixelMask>,
    /// Per working pixel, the relative standard error to reach (for example the photo noise
    /// over the pixel value); non-finite or non-positive entries use the global target.
    pub rel_error_targets: Option<&'a [f32]>,
}

impl<'a> ViewTraceInput<'a> {
    /// A view with no mask and the global error target.
    #[must_use]
    pub const fn new(view: usize, grid: WorkingGrid) -> Self {
        Self {
            view,
            grid,
            mask: None,
            rel_error_targets: None,
        }
    }

    /// This view with a pixel mask.
    #[must_use]
    pub const fn with_mask(mut self, mask: &'a PixelMask) -> Self {
        self.mask = Some(mask);
        self
    }
}

/// Everything [`trace_rig`] needs.
#[derive(Clone, Copy)]
pub struct ForwardInput<'a> {
    /// The scanned rough, in its own frame (mm).
    pub mesh: &'a RoughMesh,
    /// The transform from the mesh frame to the rig frame.
    pub alignment: Rigid,
    /// The cameras, indices and light model.
    pub rig: &'a ColourRig,
    /// Polished or frosted per triangle.
    pub surfaces: &'a SurfaceMap,
    /// The stone's refractive index model.
    pub index: &'a StoneIndex,
    /// The zone geometry in the mesh frame (mm); `None` is a single zone.
    pub zones: Option<&'a ZonedAbsorption>,
    /// Located inclusion shells (mesh frame); paths through them are removed.
    pub inclusions: &'a [InclusionShell],
    /// The camera's spectral sensitivities.
    pub camera: &'a CameraResponse,
    /// The backlight spectrum.
    pub backlight: &'a BacklightSpectrum,
    /// The views to trace.
    pub views: &'a [ViewTraceInput<'a>],
    /// The settings.
    pub options: &'a ForwardOptions,
    /// Where to keep the disk cache; `None` for no cache.
    pub cache_dir: Option<&'a Path>,
}

fn build_spectral(input: &ForwardInput<'_>) -> Result<SpectralSetup, ForwardError> {
    let opts = input.options;
    let traced_bins = if input.index.is_dispersive() && opts.trace_dispersion {
        opts.bins
    } else {
        1
    };
    let [lo, hi] = opts.lambda_range_nm;
    let bin_width = (hi - lo) / opts.bins as f64;
    let step = bin_width / opts.spectral_sub as f64;
    let mut points = Vec::with_capacity(opts.bins * opts.spectral_sub);
    let mut reference = [0.0_f64; 3];
    for b in 0..opts.bins {
        for j in 0..opts.spectral_sub {
            let lambda_nm = step.mul_add(j as f64 + 0.5, bin_width.mul_add(b as f64, lo));
            let source = input.backlight.spectral_power(lambda_nm);
            let mut weight = [0.0_f64; 3];
            for c in 0..3 {
                weight[c] = input.camera.sensitivity_at(c, lambda_nm) * source * step;
                reference[c] += weight[c];
            }
            points.push(EvalPoint {
                bin: if traced_bins == 1 { 0 } else { b },
                lambda_nm,
                weight,
            });
        }
    }
    if reference.iter().any(|r| !r.is_finite() || *r <= 0.0) {
        return Err(ForwardError::BadSpectrum(
            "the camera and backlight give no signal in the wavelength range".to_owned(),
        ));
    }
    for point in &mut points {
        for (weight, &reference_value) in point.weight.iter_mut().zip(&reference) {
            *weight /= reference_value;
        }
    }
    Ok(SpectralSetup {
        lambda_min_nm: lo,
        lambda_max_nm: hi,
        bins: opts.bins,
        traced_bins,
        eval_points: points,
    })
}

fn validate(input: &ForwardInput<'_>) -> Result<(), ForwardError> {
    input.options.validate()?;
    if input.views.is_empty() {
        return Err(ForwardError::NoViews);
    }
    let requested: Vec<usize> = input.views.iter().map(|v| v.view).collect();
    input.rig.validate_for_views(&requested)?;
    if let Some(zones) = input.zones {
        zones.validate().map_err(ForwardError::BadZoning)?;
    }
    if let StoneIndex::Constant(n) = input.index
        && !(n.is_finite() && *n >= 1.0)
    {
        return Err(ForwardError::BadOptions(
            "the constant index must be at least 1",
        ));
    }
    let views = input.rig.rig.views.len();
    for (i, v) in input.views.iter().enumerate() {
        let mask_fits = v
            .mask
            .is_none_or(|m| m.width() == v.grid.width && m.height() == v.grid.height);
        let targets_fit = v
            .rel_error_targets
            .is_none_or(|t| t.len() == v.grid.width * v.grid.height);
        let grid_ok =
            v.grid.width > 0 && v.grid.height > 0 && v.grid.scale.is_finite() && v.grid.scale > 0.0;
        if v.view >= views || !(mask_fits && targets_fit && grid_ok) {
            return Err(ForwardError::BadView(i));
        }
    }
    if let LightModel::Backlight { per_view, .. } = &input.rig.lighting.model
        && let Some(i) = input.views.iter().position(|v| v.view >= per_view.len())
    {
        return Err(ForwardError::BadLighting(format!(
            "view {} has no backlight panel",
            input.views[i].view + 1
        )));
    }
    Ok(())
}

/// Traces the rig: path records for every requested view.
///
/// `cancel` is polled between chunks of pixels; `progress` receives the finished fraction in
/// `0..=1` on the calling thread. The result does not depend on the thread count. With a cache
/// directory in the input a matching file is read instead of tracing, and a fresh trace is
/// written to it (see [`cache`]).
///
/// # Errors
///
/// [`ForwardError`] for an unusable input, or [`ForwardError::Cancelled`] when `cancel` was
/// raised (nothing is cached then).
pub fn trace_rig(
    input: &ForwardInput<'_>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<ForwardRecords, ForwardError> {
    validate(input)?;
    let opts = input.options;
    let key = cache::cache_key(input);
    if let Some(dir) = input.cache_dir
        && let Some(hit) = cache::load(dir, key)
    {
        progress(1.0);
        return Ok(hit);
    }
    let spectral = build_spectral(input)?;
    let traced_bins = spectral.traced_bins;
    let mut inclusions = Vec::with_capacity(input.inclusions.len());
    for (i, shell) in input.inclusions.iter().enumerate() {
        inclusions.push(shell.mesh().map_err(|e| ForwardError::BadInclusion(i, e))?);
    }
    let scene = Scene::try_new(input.mesh, &input.rig.rig, input.alignment)
        .map_err(ForwardError::BadRig)?;
    let n_zones = 1 + input.zones.map_or(0, |z| z.zones.len().min(MAX_ZONES));
    let requested: Vec<usize> = input.views.iter().map(|v| v.view).collect();
    let ctx = TraceCtx {
        scene,
        transform: input.alignment.frame(),
        frames: view_frames(&input.rig.rig, &input.rig.lighting, &requested),
        lighting: &input.rig.lighting,
        surfaces: input.surfaces,
        index: input.index,
        kernel: input.zones.map(ZoneKernel::new),
        inclusions,
        opts,
        eps: scene.mesh().ray_eps(),
        traced_bins,
        n_zones,
    };

    // The pixels to trace and the tasks that share them out.
    let (actives, chunks) = plan_chunks(input);

    let work = |task: usize| -> ChunkOut {
        let chunk = &chunks[task];
        trace_chunk(
            &ctx,
            &input.views[chunk.slot],
            &actives[chunk.slot][chunk.first..chunk.last],
        )
    };

    let total = chunks.len().max(1);
    let mut report = |done: usize| progress(done as f32 / total as f32);
    let mut outputs = run_indexed(chunks.len(), opts.threads, cancel, &work, &mut report);
    if outputs.iter().any(Option::is_none) {
        return Err(ForwardError::Cancelled);
    }

    let (views, total_samples, max_range) =
        assemble_views(input, &chunks, &mut outputs, traced_bins, n_zones)?;

    let mut result = ForwardRecords {
        spectral,
        n_zones,
        views,
        stats: ForwardStats {
            cache: CacheStatus::NotUsed,
            samples: total_samples,
            max_cluster_range_mm: max_range,
        },
    };
    if let Some(dir) = input.cache_dir {
        result.stats.cache = if cache::store(dir, key, &result) {
            CacheStatus::Stored
        } else {
            CacheStatus::StoreFailed
        };
    }
    progress(1.0);
    Ok(result)
}

/// The straight chord of a line through a convex box (helper shared by tests): the parameter
/// range `(t_enter, t_exit)` of the ray `origin + t dir` inside `[lo, hi]`.
#[cfg(test)]
pub(crate) fn box_chord(
    origin: glam::DVec3,
    dir: glam::DVec3,
    lo: glam::DVec3,
    hi: glam::DVec3,
) -> Option<(f64, f64)> {
    use glam::DVec3;
    let inv = DVec3::ONE / dir;
    let near = (lo - origin) * inv;
    let far = (hi - origin) * inv;
    let enter = near.min(far).max_element();
    let exit = near.max(far).min_element();
    (exit > enter).then_some((enter, exit))
}
