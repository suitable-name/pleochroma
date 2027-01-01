//! Scattering off oriented inclusions (silk, needles, platelets).
//!
//! The estimator of [`super::hg::maybe_scatter_or_extinguish`] with the scattering coefficient
//! made direction- and wavelength-dependent. Along one straight segment the direction `w` is
//! constant and the host homogeneous, so `sigma_t,k = alpha_k + sigma_s,k(w)` is constant per
//! channel and the same exponential free-path sampler applies, driven by the hero channel.
//!
//! # The medium
//!
//! `sigma_s,k(w) = sigma_HG + sum_f sigma_f(w, lambda_k)`: the plain Henyey-Greenstein haze
//! (achromatic, `GemMaterial::scattering_sigma_s`) plus the families of the material's
//! [`InclusionSet`]. A needle extinguishes `~ sin(theta)` (`theta` the angle to its axis), a
//! platelet `~ |w . m|`, random needles `pi / 4` on average; each family is scaled by
//! `(550 nm / lambda)^p`.
//!
//! # One direction, a mixture of channels
//!
//! The event picks a component `c` (the haze or one family) with probability
//! `sigma_c(w, lambda_hero) / sigma_s(w, lambda_hero)` and samples the scattered direction
//! from that component's phase function; the direction is shared by every channel. When the
//! channels' mixtures differ (families with different exponents, or a chromatic family beside
//! the achromatic haze) each channel `k` owes the ratio of its own mixture phase
//! `sum_c (sigma_c,k / sigma_s,k) p_c(w')` to the hero's at the sampled direction. The
//! estimator returns that ratio rather than applying it: the scattering-point next-event
//! estimate that follows must use the weight WITHOUT it (it evaluates the phase at the light
//! direction, not at the sampled one), and the caller multiplies it in afterwards.
//!
//! # Randoms
//!
//! Distance and direction reuse [`DISTANCE_SAMPLE_STREAM`], [`PHASE_DIR_U_STREAM`] and
//! [`PHASE_DIR_V_STREAM`]; the component choice (which also selects the axis of a random
//! needle, after remapping) has its own [`ORIENTED_COMPONENT_STREAM`].
//!
//! # Random needles
//!
//! Rutilated quartz has needles of every orientation. Their phase function is the mixture,
//! over a fixed set of [`RANDOM_NEEDLE_AXES`] axes spread evenly over a hemisphere, of the
//! needle cone of each axis weighted by its extinction `sin(theta)`. The same discrete mixture
//! is sampled and evaluated, so the two agree exactly; the quantisation is the finite number
//! of needles a real stone has.

use super::{
    super::{
        NUM_CHANNELS,
        absorption::channel_absorption_alphas_solved,
        camera::Ray,
        sampling::{DISTANCE_SAMPLE_STREAM, PHASE_DIR_U_STREAM, PHASE_DIR_V_STREAM, unit_draw},
    },
    NeeContext,
    hg::{
        ScatterRayState, ScatterStep, ScatterStepOutcome, clamped_asymmetry, clamped_sigma_s,
        henyey_greenstein_phase, sample_henyey_greenstein_direction,
    },
    oriented_step::{oriented_event, oriented_scatter_nee_xyz},
};
use crate::optics::{
    inclusions::{
        FamilyKind, InclusionSet, MAX_FAMILIES, NEEDLE_LOBE_FLOOR, ResolvedFamily,
        needle::{needle_pdf, needle_sample},
        platelet::{platelet_pdf, platelet_sample},
        spectral::spectral_factor,
    },
    polarization::StokesVector,
};
use glam::Vec3;
#[cfg(test)]
use std::cell::Cell;
use std::{cell::OnceCell, f32::consts::FRAC_PI_4, sync::LazyLock};

/// The RNG stream of the component choice. The WGSL twin (`11_oriented_scattering.wgsl`)
/// carries the same value.
pub(crate) const ORIENTED_COMPONENT_STREAM: u32 = 0x7F4A_7C15;

/// How many needle axes stand in for "every orientation" (rutilated quartz).
pub(crate) const RANDOM_NEEDLE_AXES: usize = 64;

/// Components of the mixture: the haze first, then the families.
pub(crate) const COMPONENTS: usize = 1 + MAX_FAMILIES;

/// The golden angle, radians.
const GOLDEN_ANGLE: f32 = 2.399_963_2;

/// The fixed needle axes of a random-needle family: a Fibonacci spiral over the upper
/// hemisphere (an axis and its negative are the same line).
static RANDOM_AXES: LazyLock<[Vec3; RANDOM_NEEDLE_AXES]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        let z = (i as f32 + 0.5) / RANDOM_NEEDLE_AXES as f32;
        // Separate multiply and subtract, as in the WGSL twins (`11_oriented_scattering.wgsl`,
        // `12_bragg_domains.wgsl`): a fused `mul_add` rounds differently.
        let z_sq = z * z;
        let r = (1.0 - z_sq).max(0.0).sqrt();
        let (sin, cos) = (i as f32 * GOLDEN_ANGLE).sin_cos();
        Vec3::new(r * cos, r * sin, z)
    })
});

/// A scattering medium with oriented inclusions, for one ray (one hero comb).
#[derive(Clone, Copy)]
pub(crate) struct OrientedMedium<'a> {
    /// The families.
    pub(crate) set: &'a InclusionSet,
    /// The plain haze `sigma_s`, per model unit (`GemMaterial::scattering_sigma_s`).
    pub(crate) sigma_hg_model: f32,
    /// The haze asymmetry (`GemMaterial::scattering_g`).
    pub(crate) g: f32,
    /// The ray's eight wavelengths, nanometres.
    pub(crate) lambdas: &'a [f32; NUM_CHANNELS],
    /// Which channel drives the shared geometric path.
    pub(crate) hero_idx: usize,
    /// `GemMaterial::absorption_path_scale`.
    pub(crate) path_scale: f32,
}

/// `x` rounded into `[0, 1)` for use as a remapped random.
fn unit(x: f32) -> f32 {
    x.clamp(0.0, 1.0 - 1e-6)
}

/// The unit random of the RNG stream `stream` at `(rng_seed, bounce)`, exactly as the other
/// streams of this tree draw theirs.
pub(super) const fn stream_draw(rng_seed: u32, bounce: u32, stream: u32) -> f32 {
    unit_draw(rng_seed, bounce, stream)
}

/// `sin(theta)` between the direction `w` and a needle `axis`. The square is rounded before the
/// subtraction, as in the WGSL twin and the pinned goldens (a fused `mul_add` rounds differently).
fn sin_to_axis(w: Vec3, axis: Vec3) -> f32 {
    let along = w.dot(axis);
    let along_sq = along * along;
    (1.0 - along_sq).max(0.0).sqrt()
}

/// The direction-dependent factor of a family's extinction for the propagation direction `w`:
/// the same for every wavelength.
fn family_shape(family: &ResolvedFamily, w: Vec3) -> f32 {
    match family.kind {
        FamilyKind::Needle => sin_to_axis(w, family.dir),
        FamilyKind::Platelet => w.dot(family.dir).abs(),
        FamilyKind::RandomNeedle => FRAC_PI_4,
    }
}

/// The extinction of one family at `lambda_nm`, per model unit, given its
/// [`family_shape`] for the propagation direction.
fn family_extinction(family: &ResolvedFamily, shape: f32, lambda_nm: f32) -> f32 {
    family.sigma * spectral_factor(lambda_nm, family.p) * shape
}

#[cfg(test)]
thread_local! {
    /// How many times [`NeedleWeights::new`] ran on this thread (once per incoming
    /// direction, not once per sample and per phase evaluation).
    pub(super) static NEEDLE_WEIGHT_BUILDS: Cell<u32> = const { Cell::new(0) };
}

/// The weights of the random-needle axes for one incoming direction (each axis's `sin(theta)`)
/// and their sum. They depend on the incoming direction only, so one [`OrientedFrame`] holds
/// them for the sampler and every phase evaluation of that direction.
#[derive(Clone, Copy)]
pub(crate) struct NeedleWeights {
    weights: [f32; RANDOM_NEEDLE_AXES],
    total: f32,
}

impl NeedleWeights {
    fn new(w_i: Vec3) -> Self {
        #[cfg(test)]
        NEEDLE_WEIGHT_BUILDS.with(|count| count.set(count.get() + 1));
        let axes = &*RANDOM_AXES;
        let weights: [f32; RANDOM_NEEDLE_AXES] = std::array::from_fn(|j| sin_to_axis(w_i, axes[j]));
        let total = weights.iter().sum();
        Self { weights, total }
    }
}

/// The random-needle phase function: the discrete mixture of the needle cones.
pub(crate) fn random_needle_phase(
    needles: &NeedleWeights,
    w_i: Vec3,
    beta: f32,
    rho: f32,
    w_o: Vec3,
) -> f32 {
    if needles.total <= 0.0 {
        return 0.0;
    }
    let sum: f32 = RANDOM_AXES
        .iter()
        .zip(&needles.weights)
        .map(|(axis, weight)| weight * needle_pdf(w_i, *axis, beta, rho, w_o))
        .sum();
    sum / needles.total
}

/// Draws from the random-needle mixture: `u_axis` picks the axis, `u1`/`u2` the cone sample.
pub(crate) fn random_needle_sample(
    needles: &NeedleWeights,
    w_i: Vec3,
    beta: f32,
    rho: f32,
    u_axis: f32,
    u1: f32,
    u2: f32,
) -> Vec3 {
    let target = u_axis * needles.total;
    let mut acc = 0.0f32;
    let mut chosen = RANDOM_NEEDLE_AXES - 1;
    for (j, weight) in needles.weights.iter().enumerate() {
        acc += weight;
        if target < acc {
            chosen = j;
            break;
        }
    }
    needle_sample(w_i, RANDOM_AXES[chosen], beta, rho, u1, u2)
}

/// The lobe width of a needle family as the sampler and the density read it: never below
/// [`NEEDLE_LOBE_FLOOR`], because an ideal cone (`lobe <= 0`, or NaN) has no density at the
/// direction it samples.
pub(super) const fn needle_lobe(family: &ResolvedFamily) -> f32 {
    family.lobe.max(NEEDLE_LOBE_FLOOR)
}

/// Everything about one incoming direction `w_i` that does not depend on the outgoing one: the
/// extinction of every component in every channel and the random-needle axis weights.
///
/// A segment's free-flight decision, the sampled direction, the phases and the scattering-point
/// light sample all read the same `w_i`; the frame is built once per segment
/// ([`OrientedMedium::frame`]) and travels with the scatter ([`OrientedScatter::frame`]) into
/// the next-event estimate, instead of each recomputing the spectral factors and the 64 needle
/// weights. The needle weights are built on first use, so a segment that survives pays
/// for none.
#[derive(Clone)]
pub(crate) struct OrientedFrame {
    w_i: Vec3,
    /// Per channel, the extinction of each component (the haze first), per model unit.
    sig: [[f32; COMPONENTS]; NUM_CHANNELS],
    /// The random-needle axis weights, built when a random-needle family first needs them.
    needles: OnceCell<NeedleWeights>,
}

impl OrientedFrame {
    /// The total scattering coefficient of every channel for the frame's direction, per model
    /// unit.
    pub(crate) fn sigma_s_channels(&self) -> [f32; NUM_CHANNELS] {
        self.sig.map(|sig| sig.iter().sum())
    }

    /// The random-needle axis weights of the frame's direction.
    fn needles(&self) -> &NeedleWeights {
        self.needles.get_or_init(|| NeedleWeights::new(self.w_i))
    }
}

/// The phase function of one family, per steradian.
pub(super) fn family_phase(family: &ResolvedFamily, frame: &OrientedFrame, w_o: Vec3) -> f32 {
    let w_i = frame.w_i;
    match family.kind {
        FamilyKind::Needle => needle_pdf(w_i, family.dir, needle_lobe(family), family.rho, w_o),
        FamilyKind::Platelet => platelet_pdf(w_i, family.dir, family.lobe, w_o),
        FamilyKind::RandomNeedle => {
            random_needle_phase(frame.needles(), w_i, needle_lobe(family), family.rho, w_o)
        }
    }
}

/// The normalised mixture phase for component extinctions `sig` and phases `phases`.
fn mixture(sig: &[f32; COMPONENTS], phases: &[f32; COMPONENTS]) -> f32 {
    let total: f32 = sig.iter().sum();
    if total <= 0.0 {
        return 0.0;
    }
    let weighted: f32 = sig.iter().zip(phases).map(|(s, p)| s * p).sum();
    weighted / total
}

impl OrientedMedium<'_> {
    /// Per-component extinction for direction `w` at `lambda_nm`, per model unit: the haze at
    /// index 0, the families after it (unused slots are zero).
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub(crate) fn extinctions(&self, w: Vec3, lambda_nm: f32) -> [f32; COMPONENTS] {
        self.extinctions_for_shapes(&self.shapes(w), lambda_nm)
    }

    /// The [`family_shape`] of every family for direction `w` (unused slots are zero).
    fn shapes(&self, w: Vec3) -> [f32; MAX_FAMILIES] {
        let mut shapes = [0.0f32; MAX_FAMILIES];
        for (slot, family) in shapes.iter_mut().zip(self.set.families()) {
            *slot = family_shape(family, w);
        }
        shapes
    }

    /// [`Self::extinctions`] for precomputed [`Self::shapes`].
    fn extinctions_for_shapes(
        &self,
        shapes: &[f32; MAX_FAMILIES],
        lambda_nm: f32,
    ) -> [f32; COMPONENTS] {
        let mut sig = [0.0f32; COMPONENTS];
        sig[0] = self.sigma_hg_model.max(0.0);
        for ((slot, family), shape) in sig[1..].iter_mut().zip(self.set.families()).zip(shapes) {
            *slot = family_extinction(family, *shape, lambda_nm);
        }
        sig
    }

    /// The extinctions of every channel for direction `w`, each at its own wavelength.
    pub(crate) fn extinctions_channels(&self, w: Vec3) -> [[f32; COMPONENTS]; NUM_CHANNELS] {
        let shapes = self.shapes(w);
        std::array::from_fn(|k| self.extinctions_for_shapes(&shapes, self.lambdas[k]))
    }

    /// The total scattering coefficient for direction `w` at `lambda_nm`, per model unit.
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub(crate) fn sigma_s(&self, w: Vec3, lambda_nm: f32) -> f32 {
        self.extinctions(w, lambda_nm).iter().sum()
    }

    /// The total scattering coefficient of every channel for direction `w`, per model unit.
    pub(crate) fn sigma_s_channels(&self, w: Vec3) -> [f32; NUM_CHANNELS] {
        self.extinctions_channels(w).map(|sig| sig.iter().sum())
    }

    /// The [`OrientedFrame`] of the incoming direction `w_i`.
    pub(crate) fn frame(&self, w_i: Vec3) -> OrientedFrame {
        OrientedFrame {
            w_i,
            sig: self.extinctions_channels(w_i),
            needles: OnceCell::new(),
        }
    }

    /// The phase function of every component for the turn `frame.w_i -> w_o`.
    fn phases(&self, frame: &OrientedFrame, w_o: Vec3) -> [f32; COMPONENTS] {
        let mut phases = [0.0f32; COMPONENTS];
        phases[0] = if self.sigma_hg_model > 0.0 {
            henyey_greenstein_phase(frame.w_i.dot(w_o), self.g)
        } else {
            0.0
        };
        for (slot, family) in phases[1..].iter_mut().zip(self.set.families()) {
            *slot = family_phase(family, frame, w_o);
        }
        phases
    }

    /// The mixture phase function at one wavelength.
    #[cfg(test)]
    pub(crate) fn phase(&self, lambda_nm: f32, w_i: Vec3, w_o: Vec3) -> f32 {
        mixture(
            &self.extinctions(w_i, lambda_nm),
            &self.phases(&self.frame(w_i), w_o),
        )
    }

    /// The mixture phase of every channel (each with its own wavelength's weights) and the
    /// hero's, for the turn `w_i -> w_o`. The estimators go through [`Self::channel_phases_in`]
    /// on the segment's frame; this builds a frame of its own, for the tests and the GPU checks.
    #[cfg(any(test, feature = "gpu-self-test"))]
    pub(crate) fn channel_phases(&self, w_i: Vec3, w_o: Vec3) -> (f32, [f32; NUM_CHANNELS]) {
        self.channel_phases_in(&self.frame(w_i), w_o)
    }

    /// The mixture phase of every channel and the hero's for a prebuilt [`OrientedFrame`].
    pub(super) fn channel_phases_in(
        &self,
        frame: &OrientedFrame,
        w_o: Vec3,
    ) -> (f32, [f32; NUM_CHANNELS]) {
        let phases = self.phases(frame, w_o);
        let per_channel: [f32; NUM_CHANNELS] =
            std::array::from_fn(|k| mixture(&frame.sig[k], &phases));
        (per_channel[self.hero_idx], per_channel)
    }

    /// Draws the scattered direction from the mixture at the hero wavelength: `u_c` picks the
    /// component, `u1`/`u2` drive its sampler.
    pub(crate) fn sample_direction(
        &self,
        frame: &OrientedFrame,
        u_c: f32,
        u1: f32,
        u2: f32,
    ) -> Vec3 {
        let w_i = frame.w_i;
        let sig = frame.sig[self.hero_idx];
        let total: f32 = sig.iter().sum();
        if total <= 0.0 {
            // No component can scatter here: fall back to the haze's own distribution.
            return sample_henyey_greenstein_direction(u1, u2, self.g, w_i);
        }
        let target = u_c * total;
        let mut acc = 0.0f32;
        let mut chosen = 0usize;
        let mut local = 0.0f32;
        for (c, s) in sig.iter().enumerate() {
            if *s <= 0.0 {
                continue;
            }
            chosen = c;
            local = unit((target - acc) / s);
            acc += s;
            if target < acc {
                break;
            }
        }
        if chosen == 0 {
            return sample_henyey_greenstein_direction(u1, u2, self.g, w_i);
        }
        let family = &self.set.families()[chosen - 1];
        match family.kind {
            FamilyKind::Needle => {
                needle_sample(w_i, family.dir, needle_lobe(family), family.rho, u1, u2)
            }
            FamilyKind::Platelet => platelet_sample(w_i, family.dir, family.lobe, u1, u2),
            FamilyKind::RandomNeedle => random_needle_sample(
                frame.needles(),
                w_i,
                needle_lobe(family),
                family.rho,
                local,
                u1,
                u2,
            ),
        }
    }

    /// The scatter out of the segment of `frame`: the direction it continues in, its hero phase
    /// and the per-channel ratio of each channel's mixture phase to the hero's
    /// ([`Self::sample_direction`] and [`Self::channel_phases_in`] on the one frame). The frame
    /// moves into the returned [`OrientedScatter`] for the scattering-point light sample.
    pub(crate) fn sample_scatter(
        &self,
        frame: OrientedFrame,
        t_free_model: f32,
        u: [f32; 3],
    ) -> OrientedScatter {
        let new_dir = self.sample_direction(&frame, u[0], u[1], u[2]);
        let (hero_phase, per_channel) = self.channel_phases_in(&frame, new_dir);
        let phase_ratio: [f32; NUM_CHANNELS] = std::array::from_fn(|k| {
            if hero_phase > 1e-12 {
                per_channel[k] / hero_phase
            } else {
                1.0
            }
        });
        OrientedScatter {
            t_free_model,
            new_dir,
            phase_ratio,
            hero_phase,
            frame,
        }
    }
}

/// The segment every oriented estimator of this module tree decides on: the medium, the segment's
/// ray (model units; the homogeneous estimator reads only its direction), the distance to the
/// facet it hits and the RNG stream identity `(rng_seed, bounce)`. One struct for
/// [`maybe_scatter_oriented`], `maybe_scatter_oriented_bragg`, `maybe_scatter_oriented_zoned` and
/// `maybe_scatter_oriented_zoned_bragg`, which mirror the WGSL twin's per-ray inputs.
#[derive(Clone, Copy)]
pub(crate) struct OrientedSegment<'a> {
    pub(crate) medium: &'a OrientedMedium<'a>,
    pub(crate) ray: Ray,
    pub(crate) hit_t: f32,
    pub(crate) rng_seed: u32,
    pub(crate) bounce: u32,
}

/// What [`maybe_scatter_oriented`] found when an event fired.
pub(crate) struct OrientedScatter {
    /// Where along the old direction the event is, model units.
    pub(crate) t_free_model: f32,
    /// The sampled direction.
    pub(crate) new_dir: Vec3,
    /// Per channel, the ratio of its own mixture phase to the hero's at `new_dir`; the caller
    /// multiplies it into the Stokes intensities AFTER the scattering-point NEE.
    pub(crate) phase_ratio: [f32; NUM_CHANNELS],
    /// The hero's mixture phase at `new_dir`: the density the direction was sampled with.
    pub(crate) hero_phase: f32,
    /// The frame of the segment the event fired on (its incoming direction): the scattering-point
    /// light sample reads its extinctions and needle weights instead of rebuilding them.
    pub(crate) frame: OrientedFrame,
}

/// The per-bounce extinction/scatter estimator for a medium with oriented inclusions.
///
/// The decisions of [`super::hg::maybe_scatter_or_extinguish`] with the per-channel coefficient
/// `sigma_s,k(w)` in place of the scalar, and the mixture sampler in place of Henyey-Greenstein.
/// `Some` if an event fired strictly before `hit_t`; `None` if the path survived to the facet
/// (`stokes` and `path_pdf` then carry the survival weight).
///
/// `pub(crate)`: `renderer::gpu::transport_check`'s Tier 2 check of the WGSL twin calls it.
pub(crate) fn maybe_scatter_oriented(
    segment: OrientedSegment<'_>,
    alphas: &[f32; NUM_CHANNELS],
    stokes: &mut [StokesVector; NUM_CHANNELS],
    path_pdf: &mut [f32; NUM_CHANNELS],
) -> Option<OrientedScatter> {
    let OrientedSegment {
        medium,
        ray,
        hit_t,
        rng_seed,
        bounce,
    } = segment;
    let frame = medium.frame(ray.dir);
    let sigma_s = frame.sigma_s_channels().map(|s| s / medium.path_scale);
    maybe_scatter_oriented_in(
        medium,
        SegmentFrame { frame, sigma_s },
        alphas,
        hit_t,
        (rng_seed, bounce),
        stokes,
        path_pdf,
    )
}

/// A segment's [`OrientedFrame`] with the per-channel scattering coefficient it yields, per
/// absorption-length unit (like the absorption `alphas`): computed once by the caller.
pub(super) struct SegmentFrame {
    pub(super) frame: OrientedFrame,
    pub(super) sigma_s: [f32; NUM_CHANNELS],
}

/// [`maybe_scatter_oriented`] for a segment whose [`OrientedFrame`] and `sigma_s` are already
/// built (the segment's direction is the frame's): the extinctions the decision reads and the
/// sampler and phase evaluation of the event it fires on share that one frame, and the
/// Bragg estimator that computed `sigma_s` for its tracking bound does not compute it again.
pub(super) fn maybe_scatter_oriented_in(
    medium: &OrientedMedium<'_>,
    segment: SegmentFrame,
    alphas: &[f32; NUM_CHANNELS],
    hit_t: f32,
    rng: (u32, u32),
    stokes: &mut [StokesVector; NUM_CHANNELS],
    path_pdf: &mut [f32; NUM_CHANNELS],
) -> Option<OrientedScatter> {
    let (rng_seed, bounce) = rng;
    let hero = medium.hero_idx;
    let path_scale = medium.path_scale;
    let SegmentFrame { frame, sigma_s } = segment;
    let sigma_t_hero = (alphas[hero] + sigma_s[hero]).max(1e-12);

    let dist_rand = stream_draw(rng_seed, bounce, DISTANCE_SAMPLE_STREAM);
    let one_minus_u = (1.0 - dist_rand).max(1e-7);
    let t_free = -(one_minus_u.ln()) / sigma_t_hero;
    let hit_t_scaled = hit_t * path_scale;

    if t_free < hit_t_scaled {
        let pdf_hero = sigma_t_hero * one_minus_u;
        let mut tr_args = [0f32; NUM_CHANNELS];
        for k in 0..NUM_CHANNELS {
            tr_args[k] = -(alphas[k] + sigma_s[k]) * t_free;
        }
        let tr = crate::simd::exp_f32x8(tr_args);
        for k in 0..NUM_CHANNELS {
            let weight = tr[k] * sigma_s[k] / pdf_hero;
            stokes[k] = StokesVector::unpolarized(stokes[k].intensity() * weight);
            path_pdf[k] *= (alphas[k] + sigma_s[k]) * tr[k];
        }
        let u_c = stream_draw(rng_seed, bounce, ORIENTED_COMPONENT_STREAM);
        let u1 = stream_draw(rng_seed, bounce, PHASE_DIR_U_STREAM);
        let u2 = stream_draw(rng_seed, bounce, PHASE_DIR_V_STREAM);
        Some(medium.sample_scatter(frame, t_free / path_scale, [u_c, u1, u2]))
    } else {
        let mut survive_args = [0f32; NUM_CHANNELS];
        for k in 0..NUM_CHANNELS {
            survive_args[k] = -(alphas[k] + sigma_s[k]) * hit_t_scaled;
        }
        let survive = crate::simd::exp_f32x8(survive_args);
        let survive_hero = survive[hero];
        for k in 0..NUM_CHANNELS {
            stokes[k] = stokes[k].scale(survive[k] / survive_hero.max(1e-30));
            path_pdf[k] *= survive[k];
        }
        None
    }
}

/// The phase density and direction a scatter hands to the next bounce as its MIS partner, or
/// `None` when the density is not positive.
///
/// A density of 0 (an ideal-cone lobe, a Bragg reflection) is no partner: carrying it would make
/// the escape weight `balance_heuristic(0, light)` zero and drop the lobe's energy. The GPU
/// (`08b_extend_scatter.wgsl`, `phase_pdf_this_check > 0.0`) takes weight 1 there.
pub(super) fn mis_phase_carry(hero_phase: f32, new_dir: Vec3) -> Option<(f32, Vec3)> {
    (hero_phase > 0.0).then_some((hero_phase, new_dir))
}

/// [`super::hg::try_scatter_step`] for a material with oriented inclusions: the scatter-or-
/// survive decision, the scattering-point next-event estimate and Russian roulette, with the
/// mixture phase function in place of Henyey-Greenstein. `hg::try_scatter_step` dispatches
/// here; the parameters and the return value are its own.
pub(in super::super) fn try_scatter_step_oriented(
    set: &InclusionSet,
    step: &ScatterStep<'_>,
    state: ScatterRayState<'_>,
) -> ScatterStepOutcome {
    let ScatterStep {
        ctx: mat_ctx,
        cache,
        material,
        is_extraordinary,
        solved,
        hit_t,
        rng_seed,
        bounce,
        nee,
        lambdas,
        ..
    } = *step;
    let ScatterRayState {
        current_ray,
        current_k,
        stokes,
        path_pdf,
        split_radiance,
        nee_xyz,
    } = state;
    let alphas =
        channel_absorption_alphas_solved(mat_ctx, cache, *current_k, is_extraordinary, solved);
    let medium = OrientedMedium {
        set,
        sigma_hg_model: clamped_sigma_s(material.scattering_sigma_s),
        g: clamped_asymmetry(material.scattering_g),
        lambdas,
        hero_idx: mat_ctx.hero_idx,
        path_scale: material.absorption_path_scale,
    };
    // A zoned host keeps its absorption per zone along the segment, and the shadow ray's
    // transmittance would need its own zone lengths: scattering-point NEE is off, as for the
    // zoned plain haze.
    let zoned_alphas = cache.zoned.as_ref().map(|zoned| {
        zoned.zone_alphas_solved(mat_ctx, cache, *current_k, is_extraordinary, solved)
    });
    // A play-of-color structure reflects along the segment by delta tracking; the shadow ray's
    // transmittance has no such term, so a light sample would add light the structure took away:
    // scattering-point NEE is off for every scatter of a stone with a structure.
    let nee = if zoned_alphas.is_some() || set.structure().is_some() {
        NeeContext {
            enabled: false,
            ..nee
        }
    } else {
        step.with_shadow_policy(nee)
    };
    let event = oriented_event(
        set,
        &medium,
        cache.zoned.as_ref().zip(zoned_alphas.as_ref()),
        &alphas,
        (*current_ray, hit_t, (rng_seed, bounce)),
        stokes,
        path_pdf,
    );
    let Some(scatter) = event else {
        return ScatterStepOutcome::ReachedBoundary;
    };
    let old_dir = current_ray.dir;
    let scatter_point = current_ray.origin + scatter.t_free_model * old_dir;
    step.compensate_scatter_survival(scatter.t_free_model, stokes);

    *nee_xyz += oriented_scatter_nee_xyz(
        step,
        &nee,
        &medium,
        &alphas,
        (&scatter.frame, scatter_point, old_dir),
        stokes,
        path_pdf,
    );

    // Now the sampled direction's own phase ratio goes into the continuation's weight.
    for (stokes_k, ratio) in stokes.iter_mut().zip(scatter.phase_ratio.iter()) {
        *stokes_k = stokes_k.scale(*ratio);
    }
    current_ray.origin = scatter_point;
    current_ray.dir = scatter.new_dir;
    *current_k = scatter.new_dir;
    let phase_pdf_for_mis = if step.phase_path_is_shared(&nee, *current_ray) {
        mis_phase_carry(scatter.hero_phase, scatter.new_dir)
    } else {
        None
    };
    if !step.scatter_survives(stokes, split_radiance) {
        return ScatterStepOutcome::ScatteredAndTerminated;
    }
    ScatterStepOutcome::ScatteredAndSurvived(phase_pdf_for_mis)
}
