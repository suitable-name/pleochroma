//! Zoned (color-zoned) absorption in the CPU tracer.
//!
//! A material with `GemMaterial::zoning == Some(..)` replaces the homogeneous Beer-Lambert
//! term `alpha(lambda) * path` of every interior segment by `sum_z alpha_z(lambda) * len_z`,
//! with `len_z` the length of the segment inside zone `z` ([`crate::optics::zoning`]). Refraction
//! geometry is untouched (zones share the refractive index).
//!
//! # Frame and unit chain
//!
//! 1. The tracer works in MODEL units, with the stone in its model frame.
//! 2. Zoned materials are [`AbsorptionUnit::PerMm`]: `GemMaterial::absorption_path_scale` is
//!    already "millimetres per model unit" (`render_setup::absorption_path_scale_for`,
//!    `stone_width_mm / model_width`). The segment end points are multiplied by it to give
//!    STONE MILLIMETRES (origin = the model origin).
//! 3. `ZonedAbsorption::frame` maps zone-local coordinates into that stone-mm frame; the zone
//!    kernels apply its inverse themselves. So model units -> (x `absorption_path_scale`) stone mm
//!    -> (`frame` inverse, inside the kernel) zone frame.
//! 4. The kernel's lengths are used as FRACTIONS of the segment: `len_z = L * raw_z / sum(raw)`
//!    with `L = (t1 - t0) * absorption_path_scale`, the same millimetre length the homogeneous
//!    code uses. A segment inside one zone therefore gets exactly `1.0 * L` (bit for bit the
//!    unzoned product), and the f32 kernel's rounding can never create or lose path.
//!
//! `GemMaterial::absorption` is IGNORED for a zoned material: the base zone
//! (`ZonedAbsorption::base`) takes its place. Keep them equal so a tracer that ignores zones
//! shows the same stone.
//!
//! # Preparation
//!
//! The path-length kernel ([`PreparedZoneKernels`]) depends only on the zones' geometry, frame and
//! softness, so a frame builds it once: `transport::PreparedMaterial::new` builds one `Arc` per
//! frame/pass/job and every traced sample borrows it (`trace_spectral_ray_prepared`). A mesh-shell
//! kernel owns a copy of the shell's vertices and triangles, so that is also the one copy of the
//! mesh bytes a frame retains. The per-zone tensors ([`ZonedCache`]) depend on the sample's
//! wavelength comb and are still built per sample. A caller that does not prepare builds the
//! kernels for that one trace.
//!
//! # Pleochroism
//!
//! Each zone's tensor is evaluated exactly as `absorption::channel_absorption_alphas_solved`
//! evaluates the material's own: the assigned eigenmode's E-field direction through
//! `assigned_mode_alpha` on an anisotropic host, the midpoint of the two eigen directions'
//! quadratic forms on an isotropic-by-symmetry one (`ZoneAbsorption::alpha_midpoint` is the same
//! rule). Never the orientation mean, which is what `ZoneAbsorption::alpha(.., None)` returns.
//!
//! # Fluorescence
//!
//! Emitters are not supported on a zoned material (the fluorescence vertex sampler assumes a
//! homogeneous medium): a zoned trace runs without fluorescence.

use super::{
    NUM_CHANNELS,
    absorption::{AbsorptionAxes, spectral_absorption_x8},
    camera::Ray,
    refraction::{RayMaterialContext, RayWavelengthCache, SolvedHeroMode},
};
use crate::optics::{
    birefringence::AbsorptionTensor3,
    materials::{AbsorptionUnit, GemMaterial},
    zoning::{MAX_ZONES, ZoneAbsorption, ZoneKernel, ZoneKernelF32, ZonedAbsorption, ZoningError},
};
use glam::Vec3;

mod flight;
pub(super) use flight::{FlightSample, SegmentExtinction, survival_weights};
use std::sync::Arc;

/// Zone slots in every per-zone array: the base zone, then up to [`MAX_ZONES`] shaped zones.
pub const ZONE_SLOTS: usize = MAX_ZONES + 1;

/// Per-zone, per-channel absorption coefficients (absorption-length units, i.e. per mm).
pub type ZoneAlphas = [[f32; NUM_CHANNELS]; ZONE_SLOTS];

/// Per-zone path lengths of one segment in absorption-length units (mm).
pub type ZoneLengthsMm = [f32; ZONE_SLOTS];

/// The path-length kernel a trace uses: the allocation-free f32 twin, or the f64 reference when
/// the zones contain a mesh shell (which only the f64 kernel supports).
enum ZoneKernels {
    Single(Box<ZoneKernelF32>),
    Double(Box<ZoneKernel>),
}

#[cfg(test)]
thread_local! {
    /// How many [`PreparedZoneKernels`] this thread has built (tests count them to prove a frame
    /// builds one, not one per sample). Per thread so concurrent tests cannot disturb each other.
    pub(crate) static KERNEL_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The zone kernels of one [`ZonedAbsorption`], built once and shared by every sample of a frame
/// (see the module's "Preparation" section).
///
/// The kernel depends only on the zones' geometry, frame and softness, never on the sample's
/// wavelengths, so it is the part of the zoned set-up that can be shared. A kernel over a mesh
/// shell owns a copy of the shell's vertices and triangles; sharing it through an [`Arc`] keeps
/// that copy to one per frame instead of one per traced sample.
///
/// This is an explicit object rather than a cache inside [`ZonedAbsorption`]: that type has public
/// fields editors mutate and derives `PartialEq`, so a lazily filled cache could go stale.
pub struct PreparedZoneKernels {
    inner: ZoneKernels,
    flight: Option<Box<ZoneKernel>>,
}

impl PreparedZoneKernels {
    /// Builds the kernels of `zoned`: [`ZoneKernelF32`] when it supports the zones, else the
    /// f64 [`ZoneKernel`] (mesh shells).
    ///
    /// # Errors
    ///
    /// The zoning's own [`ZonedAbsorption::validate`] error.
    pub fn new(zoned: &ZonedAbsorption) -> Result<Self, ZoningError> {
        zoned.validate()?;
        #[cfg(test)]
        KERNEL_BUILDS.with(|builds| builds.set(builds.get() + 1));
        let inner = ZoneKernelF32::new(zoned).map_or_else(
            || ZoneKernels::Double(Box::new(ZoneKernel::new(zoned))),
            |kernel| ZoneKernels::Single(Box::new(kernel)),
        );
        let flight =
            matches!(&inner, ZoneKernels::Single(_)).then(|| Box::new(ZoneKernel::new(zoned)));
        Ok(Self { inner, flight })
    }
}

/// A shareable prepared kernel bound to the exact immutable zoning it describes.
#[derive(Clone)]
pub(in crate::optics::raytracer) struct PreparedZoneSource<'a> {
    source: &'a ZonedAbsorption,
    kernels: Arc<PreparedZoneKernels>,
}

impl<'a> PreparedZoneSource<'a> {
    pub(in crate::optics::raytracer) fn new(
        source: &'a ZonedAbsorption,
    ) -> Result<Self, ZoningError> {
        Ok(Self {
            source,
            kernels: Arc::new(PreparedZoneKernels::new(source)?),
        })
    }

    fn matches(&self, zoned: &ZonedAbsorption) -> bool {
        std::ptr::eq(self.source, zoned)
    }
}

/// Everything the zoned code needs, built once per sample next to [`RayWavelengthCache`]'s
/// other per-wavelength tables: the (shared) kernel, and each zone's per-channel
/// [`AbsorptionTensor3`] (the base zone first), at the sample's wavelength comb.
pub struct ZonedCache {
    kernels: Arc<PreparedZoneKernels>,
    /// `tensors[z][k]`: zone `z`'s tensor at channel `k`'s wavelength. Zone 0 is the base. Slots
    /// from `zone_slots` on repeat the base zone and are never read.
    tensors: [[AbsorptionTensor3; NUM_CHANNELS]; ZONE_SLOTS],
    /// The base zone plus the shaped zones: the slots of `tensors` in use.
    zone_slots: usize,
}

/// One zone's per-channel tensors, built like `build_ray_wavelength_cache` builds the
/// material's own (`beta` only on a biaxial host).
pub(super) fn channel_tensors(
    zone: &ZoneAbsorption,
    lambdas: &[f32; NUM_CHANNELS],
    c_axis: Vec3,
    alpha_axis: Option<Vec3>,
    is_biaxial: bool,
) -> [AbsorptionTensor3; NUM_CHANNELS] {
    let t = &zone.tensor;
    let alpha_o = spectral_absorption_x8(&t.o_ray, lambdas);
    let alpha_e = spectral_absorption_x8(&t.e_ray, lambdas);
    let alpha_beta = if is_biaxial {
        t.beta_ray
            .as_deref()
            .map(|bands| spectral_absorption_x8(bands, lambdas))
    } else {
        None
    };
    let frame = alpha_beta.map_or_else(
        || AbsorptionTensor3::uniaxial(0.0, 0.0, c_axis),
        |_| AbsorptionTensor3::biaxial_oriented(0.0, 0.0, 0.0, c_axis, alpha_axis),
    );
    std::array::from_fn(|k| {
        frame.with_alpha(alpha_beta.map_or_else(
            || Vec3::new(alpha_o[k], alpha_o[k], alpha_e[k]),
            |beta| Vec3::new(alpha_o[k], beta[k], alpha_e[k]),
        ))
    })
}

/// The path scale required by millimetre-based zoning.
pub fn zoned_path_scale(material: &GemMaterial) -> Option<f32> {
    let scale = material.absorption_path_scale;
    (material.absorption_unit == AbsorptionUnit::PerMm && scale.is_finite() && scale > 0.0)
        .then_some(scale)
}

/// Whether a trace of `material` uses its zoning: the zoning is set, its absorption is per
/// millimetre, and it is valid. The immutable source borrow proves validity for shared kernels. [`build_zoned_cache`] returns a cache exactly when this holds, and the
/// fluorescence gate asks the same question, so the two cannot disagree.
pub(in crate::optics::raytracer) fn zoning_applies(
    material: &GemMaterial,
    prepared: Option<&PreparedZoneSource<'_>>,
) -> bool {
    let Some(zoned) = material.zoning.as_ref() else {
        return false;
    };
    if zoned_path_scale(material).is_none() {
        return false;
    }
    prepared.is_some_and(|shared| shared.matches(zoned)) || zoned.validate().is_ok()
}

/// Builds the [`ZonedCache`] of a sample, or `None` for a material without zones.
///
/// A material whose zoning is invalid (`ZonedAbsorption::validate`) or whose absorption unit is
/// not per-millimetre (the zones are in millimetres) gets no zones: the tracer treats it as
/// unzoned, so a material set up without the installers' checks cannot panic a release build.
///
/// The frame's shared kernels are used only when their bound zoning is this exact source.
pub(super) fn build_zoned_cache(
    ctx: &RayMaterialContext,
    is_biaxial: bool,
    prepared: Option<&PreparedZoneSource<'_>>,
) -> Option<ZonedCache> {
    if !zoning_applies(ctx.material, prepared) {
        return None;
    }
    let zoned = ctx.material.zoning.as_ref()?;
    let zone_slots = zoned.zones.len().min(MAX_ZONES) + 1;
    let kernels = match prepared.filter(|shared| shared.matches(zoned)) {
        Some(shared) => Arc::clone(&shared.kernels),
        None => Arc::new(PreparedZoneKernels::new(zoned).ok()?),
    };
    let tensors_of = |zone: &ZoneAbsorption| {
        channel_tensors(
            zone,
            &ctx.lambdas,
            ctx.c_axis,
            ctx.material.alpha_axis,
            is_biaxial,
        )
    };
    let base = tensors_of(&zoned.base);
    let tensors = std::array::from_fn(|i| {
        if (1..zone_slots).contains(&i) {
            zoned.zone_absorption(i).map_or(base, tensors_of)
        } else {
            base
        }
    });
    Some(ZonedCache {
        kernels,
        tensors,
        zone_slots,
    })
}

impl ZonedCache {
    pub(super) fn extinction(
        &self,
        ray: Ray,
        length: f32,
        scale: f32,
        alphas: &ZoneAlphas,
        sigma: &[f64; NUM_CHANNELS],
    ) -> SegmentExtinction<'_> {
        let kernel = match &self.kernels.inner {
            ZoneKernels::Double(kernel) => kernel,
            ZoneKernels::Single(_) => self
                .kernels
                .flight
                .as_ref()
                .expect("zoned scattering prepares its flight kernel"),
        };
        let from = ray.origin.as_dvec3() * f64::from(scale);
        let to = from + ray.dir.as_dvec3() * (f64::from(length) * f64::from(scale));
        SegmentExtinction::new(
            kernel.segment_profile(from, to),
            length,
            scale,
            alphas,
            sigma,
        )
    }

    /// Each zone's per-channel absorption coefficient for a ray of wave normal `k_hat`, assigned
    /// to eigenmode `is_extraordinary`. Unused zone slots are zero.
    ///
    /// The axes the tensors are read along are the material's own
    /// (`absorption::AbsorptionAxes`); only the tensor differs per zone.
    ///
    /// `solved` is the hero mode a path already solved, read instead of solving it again (see
    /// [`AbsorptionAxes::of_solved`]); `None` solves it here, with the same bits.
    pub(crate) fn zone_alphas_solved(
        &self,
        ctx: &RayMaterialContext,
        cache: &RayWavelengthCache,
        k_hat: Vec3,
        is_extraordinary: bool,
        solved: Option<&SolvedHeroMode>,
    ) -> ZoneAlphas {
        let axes = AbsorptionAxes::of_solved(ctx, cache, k_hat, is_extraordinary, solved);
        let mut out = [[0.0f32; NUM_CHANNELS]; ZONE_SLOTS];
        for (slot, tensors) in out.iter_mut().zip(&self.tensors[..self.zone_slots]) {
            for (alpha, tensor) in slot.iter_mut().zip(tensors) {
                *alpha = axes.alpha(tensor);
            }
        }
        out
    }

    /// Per-zone path length (absorption-length units, mm) of the part of the ray
    /// `origin + dir * t` with `t` in `[t0, t1]` (model units), see the module notes for the
    /// frame chain and why the kernel's lengths are used as fractions.
    pub(crate) fn lengths_mm(
        &self,
        origin: Vec3,
        dir: Vec3,
        t0: f32,
        t1: f32,
        path_scale: f32,
    ) -> ZoneLengthsMm {
        let mut out = [0.0f32; ZONE_SLOTS];
        let scaled = (t1 - t0) * path_scale;
        if scaled.is_nan() || scaled <= 0.0 {
            return out;
        }
        let from = (origin + dir * t0) * path_scale;
        let to = (origin + dir * t1) * path_scale;
        let fractions = self.kernels.fractions(from, to);
        for (o, f) in out.iter_mut().zip(fractions) {
            *o = scaled * f;
        }
        out
    }
}

impl PreparedZoneKernels {
    /// The share of the segment `from..to` (stone millimetres) that lies in each zone slot, the
    /// base zone first; the shares sum to one. A degenerate kernel answer charges the base zone
    /// rather than lose the path. The kernel's raw lengths are used as fractions only (see the
    /// module notes), so f32 rounding can never create or lose path.
    pub(crate) fn fractions(&self, from: Vec3, to: Vec3) -> [f32; ZONE_SLOTS] {
        let raw: [f32; ZONE_SLOTS] = match &self.inner {
            ZoneKernels::Single(kernel) => kernel.lengths(from, to),
            ZoneKernels::Double(kernel) => {
                // Zone path lengths in model units fit f32 (the GPU kernels use f32); glam's
                // narrowing conversion rounds to nearest.
                kernel
                    .lengths(from.as_dvec3(), to.as_dvec3())
                    .map(|l| glam::DVec2::new(l, 0.0).as_vec2().x)
            }
        };
        let total: f32 = raw.iter().sum();
        if total.is_nan() || total <= 0.0 {
            let mut out = [0.0f32; ZONE_SLOTS];
            out[0] = 1.0;
            return out;
        }
        raw.map(|r| r / total)
    }
}

/// `sum_z (alpha_z[k] + sigma_s) * lengths[z]` per channel: the optical depth of a segment in
/// absorption-length units. `sigma_s = 0.0` is the plain absorption depth (adding `+0.0` is an
/// exact no-op), a scattering medium passes its achromatic extinction share.
pub fn optical_depths(
    alphas: &ZoneAlphas,
    lengths: &ZoneLengthsMm,
    sigma_s: f32,
) -> [f32; NUM_CHANNELS] {
    let mut depth = [0.0f32; NUM_CHANNELS];
    for (zone_alphas, &len) in alphas.iter().zip(lengths) {
        for (d, &alpha) in depth.iter_mut().zip(zone_alphas) {
            *d = (alpha + sigma_s).mul_add(len, *d);
        }
    }
    depth
}

/// [`optical_depths`] with a scattering coefficient per channel (`sigma_s[k]`, absorption-length
/// units): the optical depth of a segment in a medium whose scattering depends on the
/// wavelength, as the oriented inclusions' does.
#[cfg(test)]
pub fn optical_depths_spectral(
    alphas: &ZoneAlphas,
    lengths: &ZoneLengthsMm,
    sigma_s: &[f32; NUM_CHANNELS],
) -> [f32; NUM_CHANNELS] {
    let mut depth = [0.0f32; NUM_CHANNELS];
    for (zone_alphas, &len) in alphas.iter().zip(lengths) {
        for ((d, &alpha), &sigma) in depth.iter_mut().zip(zone_alphas).zip(sigma_s) {
            *d = (alpha + sigma).mul_add(len, *d);
        }
    }
    depth
}

/// The per-channel optical depth of one straight interior segment (the ray from `ray.origin`
/// along `ray.dir`, `path_len` model units long), or `None` when the material has no zones, in
/// which case the caller keeps the homogeneous path.
///
/// The zoned replacement for the homogeneous `alpha * scaled_path_len` of
/// `absorption::apply_segment_absorption_solved`.
///
/// `mode` is the wave normal, the assigned eigenmode and the hero mode the path already solved
/// for them, if any (see [`ZonedCache::zone_alphas_solved`]).
pub(super) fn segment_optical_depths(
    ctx: &RayMaterialContext,
    cache: &RayWavelengthCache,
    mode: (Vec3, bool, Option<&SolvedHeroMode>),
    ray: Ray,
    path_len: f32,
) -> Option<[f32; NUM_CHANNELS]> {
    let zoned = cache.zoned.as_ref()?;
    let (k_hat, is_extraordinary, solved) = mode;
    let alphas = zoned.zone_alphas_solved(ctx, cache, k_hat, is_extraordinary, solved);
    let lengths = zoned.lengths_mm(
        ray.origin,
        ray.dir,
        0.0,
        path_len,
        ctx.material.absorption_path_scale,
    );
    Some(optical_depths(&alphas, &lengths, 0.0))
}
