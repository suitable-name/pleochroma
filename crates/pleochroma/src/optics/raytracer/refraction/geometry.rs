//! Per-bounce refractive-index/incidence-angle geometry: [`BounceRefractionGeometry`]
//! and the functions that build it from a bounce's wave normal, facet normal, and
//! cached per-sample wavelength data.

use super::context::{RayMaterialContext, RayWavelengthCache};
use crate::optics::{
    birefringence::{BiaxialIndicatrix, BirefringenceParams},
    raytracer::{
        NUM_CHANNELS,
        uniaxial_fresnel::{UniaxialFrame, frame::incidence_cross},
    },
};
use glam::Vec3;

/// Per-bounce refractive-index and incidence-angle quantities, computed once at the top
/// of each bounce, before the TIR / partial-reflect / refract branches choose a path.
///
/// `pub(crate)` with `Default`, so `renderer::gpu::transport_check` can build one for
/// `apply_frosted_bounce` by setting only the fields that function reads (`cos_i`, `n1`,
/// `n2`, `sin2_t`).
#[derive(Clone, Copy, Default)]
pub(crate) struct BounceRefractionGeometry {
    pub(crate) cos_i: f32,
    pub(crate) sin_i: f32,
    pub(crate) is_biaxial: bool,
    pub(crate) n_o_hero: f32,
    pub(crate) n_e_hero: f32,
    pub(crate) hero_indicatrix: Option<BiaxialIndicatrix>,
    pub(crate) n_biax_a_hero: f32,
    pub(crate) n_biax_b_hero: f32,
    pub(crate) n_o_ch: [f32; NUM_CHANNELS],
    /// The per-sample `RayWavelengthCache::n_e_ch`, for the closed-form uniaxial solves.
    pub(crate) n_e_ch: [f32; NUM_CHANNELS],
    pub(crate) n_biax_a_ch: [f32; NUM_CHANNELS],
    pub(crate) n1: f32,
    pub(crate) n2: f32,
    pub(crate) sin2_t: f32,
    pub(crate) n1_ch: [f32; NUM_CHANNELS],
    pub(crate) n2_ch: [f32; NUM_CHANNELS],
    pub(crate) sin2_t_ch: [f32; NUM_CHANNELS],
    /// The local frame `uniaxial_fresnel`'s closed-form solver needs, built once per bounce
    /// (see `UniaxialFrame::build`). `Some` only for a genuinely uniaxial material
    /// (`is_anisotropic && !is_biaxial`); `None` otherwise, and the `apply_*` functions
    /// take their scalar-Fresnel or biaxial path.
    pub(crate) uniaxial_frame: Option<UniaxialFrame>,
}

/// Builds [`BounceRefractionGeometry`] for the current bounce. Touches no accumulator
/// (`stokes`, `path_pdf`, `radiance`) and mutates no loop state -- a pure
/// "compute from this bounce's inputs and return" step.
///
/// `theta_c` (the angle against the c-axis used to evaluate the direction-dependent
/// extraordinary index) must be measured against the wave normal `k`, not the
/// Poynting/energy direction `S`. On an air->crystal entry (`!inside_gem`) this is
/// mildly circular: the refracted wave normal depends on `n2`, which (for the
/// extraordinary index) depends on `theta_c`, which depends on the refracted wave
/// normal. Resolved with 2 fixed-point iterations, seeded from the ordinary index `n_o`
/// (an isotropic first guess, exactly correct if the path turns out to be the ordinary
/// eigenmode); `k_hat == S` trivially outside the crystal (isotropic air). While
/// already inside the crystal, `k_hat` is the caller's own tracked wave normal
/// (`current_k` in `transport`, carried and re-evaluated across bounces -- see
/// `poynting_dir_for_mode`), so the angle is read directly from it.
///
/// Returns `(sin, cos)` of that angle: the cosine is `|k . c|` clamped to `[0, 1]`, the sine
/// follows from it, so no inverse trigonometry runs.
///
/// Only applies to the uniaxial ordinary/extraordinary approximation -- a biaxial
/// material never consults its result (see the biaxial per-channel/per-mode block in
/// [`compute_bounce_refraction_geometry`] for its own, separate iteration via
/// `BiaxialIndicatrix::resolve_entry_mode`); callers guard `is_biaxial` themselves.
///
/// `hero_seed` is the hero's `(n_o, n_e)` pair, read from the per-sample cache by the caller.
pub(crate) fn theta_c_for_bounce(
    ctx: &RayMaterialContext,
    normal: Vec3,
    k_hat: Vec3,
    cos_i: f32,
    inside_gem: bool,
    is_biaxial: bool,
    hero_seed: (f32, f32),
) -> (f32, f32) {
    let c_axis = ctx.c_axis;
    let is_anisotropic = ctx.is_anisotropic;
    // The hero's ordinary and extraordinary index (`RayWavelengthCache::n_o_ch`/`n_e_ch`):
    // the e-index is the material's own e-ray curve where it has one (Quartz, Amethyst,
    // Citrine, Rutile), else the constant offset, evaluated once per sample, not per bounce.
    let (n_ord_seed, n_ext_seed) = hero_seed;

    if !inside_gem && is_anisotropic && !is_biaxial {
        let mut n_guess = n_ord_seed;
        let mut sin_cos = (0.0f32, 1.0f32);
        for _ in 0..2 {
            let eta_guess = 1.0 / n_guess;
            let sin2_t_guess = snell_sin2_t(eta_guess, cos_i);
            if sin2_t_guess > 1.0 {
                break;
            }
            let cos_t_guess = (1.0 - sin2_t_guess).max(0.0).sqrt();
            let wave_dir_guess =
                (eta_guess * k_hat + eta_guess.mul_add(cos_i, -cos_t_guess) * normal).normalize();
            let cos_theta_wave = wave_dir_guess.dot(c_axis).clamp(-1.0, 1.0).abs();
            sin_cos = (sin_from_cos(cos_theta_wave), cos_theta_wave);
            n_guess = BirefringenceParams::effective_extraordinary_index_sc(
                n_ord_seed, n_ext_seed, sin_cos.0, sin_cos.1,
            );
        }
        sin_cos
    } else {
        let cos_t = k_hat.dot(c_axis).clamp(-1.0, 1.0).abs();
        (sin_from_cos(cos_t), cos_t)
    }
}

/// Snell's law for the squared sine of the transmitted angle, `eta^2 * (1 - cos_i^2)`.
///
/// `eta` is `n_incident / n_transmitted`; a result above 1 means total internal reflection. The
/// one place this arithmetic lives, so every CPU site rounds the same way.
#[inline]
#[must_use]
pub(super) fn snell_sin2_t(eta: f32, cos_i: f32) -> f32 {
    eta * eta * cos_i.mul_add(-cos_i, 1.0)
}

/// Sine of an angle from its non-negative cosine, factored to avoid cancellation near 1.
fn sin_from_cos(cos_t: f32) -> f32 {
    ((1.0 - cos_t) * (1.0 + cos_t)).max(0.0).sqrt()
}

/// Per-channel ordinary indices only, `dispersion.evaluate(lambdas[k])` per channel, for the
/// per-sample [`RayWavelengthCache`] build.
pub(super) fn per_channel_ordinary_indices(ctx: &RayMaterialContext) -> [f32; NUM_CHANNELS] {
    std::array::from_fn(|k| ctx.material.dispersion.evaluate(ctx.lambdas[k]))
}

/// Per-channel effective-extraordinary indices (`n_eff_ch`) against the shared `theta_c`, given
/// as its `(sin, cos)` pair (see [`theta_c_for_bounce`]), reading the `theta_c`-independent ordinary and extraordinary
/// indices (`n_o_ch`, `n_e_ch`) back from [`RayWavelengthCache`].
fn per_channel_effective_extraordinary_indices(
    ctx: &RayMaterialContext,
    n_ord_ch: &[f32; NUM_CHANNELS],
    n_ext_ch: &[f32; NUM_CHANNELS],
    sin_cos_theta_c: (f32, f32),
) -> [f32; NUM_CHANNELS] {
    let is_anisotropic = ctx.is_anisotropic;
    let mut n_eff_ch = [0.0f32; NUM_CHANNELS];
    // The shared `theta_c` pair for all channels, and (0, 1) for an isotropic stone
    // (the WGSL twin `bounce_index_setup` guards it the same way).
    let (sin_t, cos_t) = if is_anisotropic {
        sin_cos_theta_c
    } else {
        (0.0, 1.0)
    };
    for k in 0..NUM_CHANNELS {
        let n_ord_k = n_ord_ch[k];
        n_eff_ch[k] = if is_anisotropic {
            BirefringenceParams::effective_extraordinary_index_sc(
                n_ord_k,
                n_ext_ch[k],
                sin_t,
                cos_t,
            )
        } else {
            n_ord_k
        };
    }
    n_eff_ch
}

/// Genuinely biaxial per-channel mode indices, and -- at an air->crystal entry -- the
/// per-mode wave-normal directions those indices were resolved at. Unlike the uniaxial
/// arrays, neither eigenmode here has a direction-independent index: "mode A" names the
/// faster (lower-index) root of `wave_indices` and "mode B" the slower (higher-index)
/// root at the relevant wave-normal direction -- an arbitrary but self-consistent
/// relabelling of `is_extraordinary`'s two slots, not a claim that "mode B" is always
/// what was "extraordinary" in the uniaxial arrays.
///
/// The wave-normal direction feeding each channel's index lookup is resolved once from
/// the hero channel's own indicatrix -- mirroring `theta_c` (one shared geometric
/// direction reused for every channel; only the index magnitude varies per channel).
/// Entering the crystal this needs `resolve_entry_mode`'s fixed-point iteration (the
/// direction depends on the index, which depends on the direction) run once per mode,
/// since neither mode has a constant index to seed the other from. Already inside the
/// crystal, `k_hat` is the caller's own tracked wave normal (`current_k` in
/// `transport`), so both modes share it directly with no iteration -- both biaxial
/// modes walk off (see `poynting_dir_for_mode`'s doc comment), so `k_hat` here is
/// genuinely not the same as `Ray::dir`/`S` while inside the crystal in either mode,
/// unlike the uniaxial ordinary eigenmode.
fn hero_biaxial_wave_dirs(
    cache: &RayWavelengthCache,
    normal: Vec3,
    k_hat: Vec3,
    cos_i: f32,
    inside_gem: bool,
    is_biaxial: bool,
    n_ord_seed: f32,
) -> (Option<BiaxialIndicatrix>, Vec3, Vec3) {
    // `is_biaxial` and `cache.hero_indicatrix.is_some()` are the same condition, so
    // this guard is redundant with the cached value but kept explicit.
    let hero_indicatrix = if is_biaxial {
        cache.hero_indicatrix
    } else {
        None
    };
    let (wave_dir_first, wave_dir_second) =
        hero_indicatrix.map_or((Vec3::ZERO, Vec3::ZERO), |ind| {
            if inside_gem {
                (k_hat, k_hat)
            } else {
                let (_, dir_first) =
                    ind.resolve_entry_mode(k_hat, normal, cos_i, n_ord_seed, false);
                let (_, dir_second) =
                    ind.resolve_entry_mode(k_hat, normal, cos_i, n_ord_seed, true);
                (dir_first, dir_second)
            }
        });
    (hero_indicatrix, wave_dir_first, wave_dir_second)
}

/// Per-channel biaxial mode-A/mode-B indices, each channel's own indicatrix evaluated
/// at the shared hero wave-normal directions from [`hero_biaxial_wave_dirs`]. Zero
/// (the array default) for a non-biaxial material or a channel with no indicatrix.
///
/// The first array is mode A's (read at `first_dir`), the second mode B's (read at `second_dir`).
fn per_channel_biaxial_indices(
    cache: &RayWavelengthCache,
    is_biaxial: bool,
    first_dir: Vec3,
    second_dir: Vec3,
) -> ([f32; NUM_CHANNELS], [f32; NUM_CHANNELS]) {
    let mut n_first_ch = [0.0f32; NUM_CHANNELS];
    let mut n_second_ch = [0.0f32; NUM_CHANNELS];
    if is_biaxial {
        // Inside the stone both modes share the wave normal, so one solve serves both.
        let shared_dir = first_dir == second_dir;
        for k in 0..NUM_CHANNELS {
            if let Some(ind_k) = cache.biaxial_ch[k] {
                let first_indices = ind_k.wave_indices(first_dir);
                let second_indices = if shared_dir {
                    first_indices
                } else {
                    ind_k.wave_indices(second_dir)
                };
                n_first_ch[k] = first_indices.1;
                n_second_ch[k] = second_indices.0;
            }
        }
    }
    (n_first_ch, n_second_ch)
}

/// Per-channel `n1`/`n2`/`sin2(theta_t)`, evaluated against the SAME shared incidence
/// geometry (`cos_i`, the facet normal) as the hero -- only the index (`n_medium_ch`)
/// varies by channel.
fn per_channel_medium_indices(
    inside_gem: bool,
    n_medium_ch: [f32; NUM_CHANNELS],
    cos_i: f32,
) -> (
    [f32; NUM_CHANNELS],
    [f32; NUM_CHANNELS],
    [f32; NUM_CHANNELS],
) {
    let mut n1_ch = [0.0f32; NUM_CHANNELS];
    let mut n2_ch = [0.0f32; NUM_CHANNELS];
    let mut sin2_t_ch = [0.0f32; NUM_CHANNELS];
    for k in 0..NUM_CHANNELS {
        let n1k = if inside_gem { n_medium_ch[k] } else { 1.0 };
        let n2k = if inside_gem { 1.0 } else { n_medium_ch[k] };
        let etak = n1k / n2k;
        n1_ch[k] = n1k;
        n2_ch[k] = n2k;
        sin2_t_ch[k] = snell_sin2_t(etak, cos_i);
    }
    (n1_ch, n2_ch, sin2_t_ch)
}

pub(crate) fn compute_bounce_refraction_geometry(
    ctx: &RayMaterialContext,
    cache: &RayWavelengthCache,
    normal: Vec3,
    k_hat: Vec3,
    inside_gem: bool,
    is_extraordinary: bool,
) -> BounceRefractionGeometry {
    let material = ctx.material;
    let hero_idx = ctx.hero_idx;
    let is_anisotropic = ctx.is_anisotropic;

    // Angle of incidence measured against the wave normal `k_hat`, not the
    // Poynting/energy direction `S`. `k_hat == S` trivially outside the crystal
    // (isotropic air) and for the uniaxial ordinary eigenmode. Computed up front since
    // the fixed-point iteration below needs it to seed a trial refraction.
    let cos_i = (-k_hat).dot(normal).clamp(0.0, 1.0);
    let sin_i = incidence_cross(k_hat, normal).length();

    // Each channel evaluates the dispersion at its own wavelength. The traced geometric
    // path is still driven by the hero channel alone; only the per-channel Stokes
    // bookkeeping is wavelength-correct.
    // Biaxial (three distinct principal indices), as opposed to the uniaxial
    // ordinary/extraordinary approximation the other anisotropic materials use.
    let is_biaxial = material.biaxial_delta_beta_alpha.is_some();

    let n_ord_seed = cache.n_o_ch[hero_idx];
    let sin_cos_theta_c = theta_c_for_bounce(
        ctx,
        normal,
        k_hat,
        cos_i,
        inside_gem,
        is_biaxial,
        (n_ord_seed, cache.n_e_ch[hero_idx]),
    );

    let n_ord_ch = cache.n_o_ch;
    let n_ext_ch = cache.n_e_ch;
    let n_eff_ch =
        per_channel_effective_extraordinary_indices(ctx, &n_ord_ch, &n_ext_ch, sin_cos_theta_c);
    let n_ord_hero = n_ord_ch[hero_idx];
    // The hero's true extraordinary index, from `extraordinary_index_at` (the same value
    // `theta_c_for_bounce`'s seed uses), so the walk-off direction
    // (`BirefringenceParams::extraordinary_poynting_dir`) follows n_e(lambda). A material
    // with no e-curve falls back to `n_o + birefringence_delta`.
    let n_ext_hero = n_ext_ch[hero_idx];

    let (hero_indicatrix, wave_dir_first, wave_dir_second) = hero_biaxial_wave_dirs(
        cache, normal, k_hat, cos_i, inside_gem, is_biaxial, n_ord_seed,
    );
    let (n_biax_first_ch, n_biax_second_ch) =
        per_channel_biaxial_indices(cache, is_biaxial, wave_dir_first, wave_dir_second);
    // Self-consistency: the hero's own per-mode index, read back out of the per-channel
    // arrays above (a lookup, not an independent recomputation), mirroring how the
    // uniaxial branch defines `n_o_hero := n_o_ch[hero_idx]`. Using the same array
    // element at both the hero-level refraction below and the per-channel loop's own
    // `k == hero_idx` iteration guarantees bit-identical directions -- otherwise the
    // hero channel could spuriously fail its own direction-match check against itself,
    // chromatically self-terminating on every biaxial entry.
    let n_biax_first_hero = n_biax_first_ch[hero_idx];
    let n_biax_second_hero = n_biax_second_ch[hero_idx];

    // Which per-channel index represents "the medium this ray is currently in". While
    // inside an anisotropic crystal, this is mode A or mode B depending on which
    // eigenmode the path was stochastically assigned to at its most recent entry
    // (`is_extraordinary`, set in the refract branch below). Outside the crystal this
    // keeps using the mode B array. `n_mode_a_ch`/`n_mode_b_ch` select between the
    // uniaxial and biaxial arrays; for a non-biaxial material this is the
    // `n_o_ch`/`n_eff_ch` pair.
    let n_mode_first_ch = if is_biaxial {
        n_biax_first_ch
    } else {
        n_ord_ch
    };
    let n_mode_second_ch = if is_biaxial {
        n_biax_second_ch
    } else {
        n_eff_ch
    };
    let n_medium_ch: [f32; NUM_CHANNELS] = if is_anisotropic && inside_gem && !is_extraordinary {
        n_mode_first_ch
    } else {
        n_mode_second_ch
    };
    let n_medium_hero = n_medium_ch[hero_idx];

    let n1 = if inside_gem { n_medium_hero } else { 1.0 };
    let n2 = if inside_gem { 1.0 } else { n_medium_hero };
    let eta = n1 / n2;
    let sin2_t = snell_sin2_t(eta, cos_i);

    let (n1_ch, n2_ch, sin2_t_ch) = per_channel_medium_indices(inside_gem, n_medium_ch, cos_i);

    // Built once per bounce, shared by every channel's own closed-form solve at this
    // interface -- see `BounceRefractionGeometry::uniaxial_frame`'s own doc comment.
    let uniaxial_frame = (is_anisotropic && !is_biaxial)
        .then(|| UniaxialFrame::build(k_hat, normal, ctx.c_axis, cos_i));

    BounceRefractionGeometry {
        cos_i,
        sin_i,
        is_biaxial,
        n_o_hero: n_ord_hero,
        n_e_hero: n_ext_hero,
        hero_indicatrix,
        n_biax_a_hero: n_biax_first_hero,
        n_biax_b_hero: n_biax_second_hero,
        n_o_ch: n_ord_ch,
        n_e_ch: n_ext_ch,
        n_biax_a_ch: n_biax_first_ch,
        n1,
        n2,
        sin2_t,
        n1_ch,
        n2_ch,
        sin2_t_ch,
        uniaxial_frame,
    }
}

/// Recovers the mode's Poynting (energy/ray) direction `S` for a freshly-computed wave
/// normal `k` -- needed after a reflection event, where the reflection law
/// (`k' = reflect(k, normal)`) acts on `k` directly and `S'` must be re-evaluated (not
/// carried over from before the reflection), since the mode's own index and walk-off
/// angle both depend on the wave-normal direction, which the reflection just changed.
///
/// Returns `k` unchanged (`S == k`, no walk-off) outside the crystal (`!inside_gem`,
/// isotropic air), for an isotropic material (`!ctx.is_anisotropic`), and for the
/// uniaxial ordinary eigenmode (`!is_extraordinary` while `!geo.is_biaxial`). A biaxial
/// material's two modes ("mode A"/"mode B") both walk off -- see
/// `hero_biaxial_wave_dirs`'s doc comment -- so [`BiaxialIndicatrix::mode_poynting_dir`]
/// is called unconditionally whenever `geo.is_biaxial`.
#[must_use]
#[cfg(test)]
pub(crate) fn poynting_dir_for_mode(
    ctx: &RayMaterialContext,
    geo: &BounceRefractionGeometry,
    k: Vec3,
    inside_gem: bool,
    is_extraordinary: bool,
) -> Vec3 {
    if !inside_gem || !ctx.is_anisotropic {
        return k;
    }
    if geo.is_biaxial {
        geo.hero_indicatrix
            .map_or(k, |ind| ind.mode_poynting_dir(k, is_extraordinary))
    } else if is_extraordinary {
        BirefringenceParams::extraordinary_poynting_dir(k, ctx.c_axis, geo.n_o_hero, geo.n_e_hero)
    } else {
        k
    }
}

#[cfg(test)]
mod walk_off_dispersion_tests {
    use super::{super::wavelength_cache::build_ray_wavelength_cache, *};
    use crate::optics::materials::GemMaterial;

    /// The Fraunhofer d, F and C lines (nm).
    const LINES_NM: [f32; 3] = [589.3, 486.1, 656.3];

    /// The hero geometry of an air->crystal entry at normal incidence, every channel
    /// at `lambda_nm`.
    fn geometry_at(material: &GemMaterial, lambda_nm: f32) -> BounceRefractionGeometry {
        let ctx = RayMaterialContext {
            material,
            lambdas: [lambda_nm; NUM_CHANNELS],
            hero_idx: 0,
            c_axis: Vec3::Y,
            is_anisotropic: true,
            enable_internal_mode_coupling: false,
        };
        let cache = build_ray_wavelength_cache(&ctx);
        compute_bounce_refraction_geometry(&ctx, &cache, Vec3::Z, Vec3::NEG_Z, false, false)
    }

    /// The walk-off a plate of thickness `t` shows is `t * tan(rho)`, with `rho` the
    /// angle between the Poynting direction and the wave normal. For the hero's index
    /// pair this must match the analytic `tan rho = (n_o^2 - n_e^2) sin cos / (n_o^2
    /// sin^2 + n_e^2 cos^2)` at the d, F and C lines, with `n_e` the material's REAL
    /// `n_e(lambda)` (`extraordinary_index_at`), not `n_o + birefringence_delta`.
    #[test]
    fn plate_walk_off_uses_the_real_extraordinary_index_at_d_f_and_c() {
        let theta = 45.0f32.to_radians();
        let wave_normal = Vec3::new(theta.sin(), theta.cos(), 0.0);
        for name in [
            "Quartz",
            "Amethyst",
            "Citrine",
            "Rutile",
            "Sapphire",
            "Ruby",
            "Synthetic Moissanite",
            "Benitoite",
        ] {
            let material =
                GemMaterial::by_name(name).unwrap_or_else(|| panic!("{name} must resolve"));
            for lambda_nm in LINES_NM {
                let geo = geometry_at(&material, lambda_nm);
                let n_ord = material.dispersion.evaluate(lambda_nm);
                let n_ext = material.extraordinary_index_at(lambda_nm, n_ord);
                assert_eq!(geo.n_o_hero.to_bits(), n_ord.to_bits(), "{name} n_o");
                assert_eq!(geo.n_e_hero.to_bits(), n_ext.to_bits(), "{name} n_e");

                let s = BirefringenceParams::extraordinary_poynting_dir(
                    wave_normal,
                    Vec3::Y,
                    geo.n_o_hero,
                    geo.n_e_hero,
                );
                let measured = f64::from(s.cross(wave_normal).length() / s.dot(wave_normal));

                let (ordinary_sq, extraordinary_sq) =
                    (f64::from(n_ord).powi(2), f64::from(n_ext).powi(2));
                let (sin_t, cos_t) = (f64::from(theta.sin()), f64::from(theta.cos()));
                let ordinary_term = ordinary_sq * sin_t * sin_t;
                let extraordinary_term = extraordinary_sq * cos_t * cos_t;
                let expected = ((ordinary_sq - extraordinary_sq) * sin_t * cos_t
                    / (ordinary_term + extraordinary_term))
                    .abs();
                assert!(
                    (measured - expected).abs() <= 2e-4 * expected,
                    "{name} at {lambda_nm} nm: tan(rho) {measured} vs analytic {expected} \
                     (f32 cross product of two near-parallel unit vectors, so 2e-4 not 1e-4)"
                );
            }
        }
    }

    /// With a genuine e-curve the doubling disperses: Sapphire's `n_o - n_e` is larger at
    /// F than at C, so the walk-off differs by color. A material without a curve keeps
    /// the constant offset, bit for bit.
    #[test]
    fn walk_off_disperses_only_for_materials_with_an_e_curve() {
        let spread = |name: &str, lambda_nm: f32| {
            let material = GemMaterial::by_name(name).expect("built-in material");
            let geo = geometry_at(&material, lambda_nm);
            geo.n_e_hero - geo.n_o_hero
        };
        let sapphire_f = spread("Sapphire", 486.1);
        let sapphire_c = spread("Sapphire", 656.3);
        assert!(
            (sapphire_f - sapphire_c).abs() > 1e-4,
            "Sapphire n_e - n_o at F ({sapphire_f}) and C ({sapphire_c}) must differ"
        );

        let zircon = GemMaterial::by_name("Zircon").expect("Zircon");
        for lambda_nm in LINES_NM {
            let geo = geometry_at(&zircon, lambda_nm);
            assert_eq!(
                geo.n_e_hero.to_bits(),
                (geo.n_o_hero + zircon.birefringence_delta).to_bits(),
                "Zircon (no e-curve) at {lambda_nm} nm keeps the constant offset"
            );
        }
    }

    /// The per-sample cache holds each channel's extraordinary index, bit for bit
    /// what `extraordinary_index_at` returns, and the closed-form uniaxial solves read it from
    /// the geometry (one dispersion evaluation per channel per sample, none per bounce).
    #[test]
    fn cached_extraordinary_indices_equal_the_dispersion_evaluation() {
        let lambdas = [420.0, 460.0, 500.0, 540.0, 580.0, 620.0, 660.0, 700.0];
        for name in ["Quartz", "Rutile", "Zircon", "Sapphire"] {
            let material = GemMaterial::by_name(name).expect("built-in material");
            let ctx = RayMaterialContext {
                material: &material,
                lambdas,
                hero_idx: 2,
                c_axis: Vec3::Y,
                is_anisotropic: true,
                enable_internal_mode_coupling: false,
            };
            let cache = build_ray_wavelength_cache(&ctx);
            let geo = compute_bounce_refraction_geometry(
                &ctx,
                &cache,
                Vec3::Z,
                Vec3::new(0.3, 0.1, -1.0).normalize(),
                true,
                true,
            );
            for (k, &lambda) in lambdas.iter().enumerate() {
                let n_o = material.dispersion.evaluate(lambda);
                let n_e = material.extraordinary_index_at(lambda, n_o);
                assert_eq!(
                    cache.n_e_ch[k].to_bits(),
                    n_e.to_bits(),
                    "{name} channel {k}"
                );
                assert_eq!(geo.n_e_ch[k].to_bits(), n_e.to_bits(), "{name} channel {k}");
            }
        }
    }

    /// A bounce reads the cached `n_e_ch` and never evaluates the dispersion again. A
    /// cache whose entries were moved away from the material's own values is what the geometry
    /// reports, hero and every channel, so no per-bounce `extraordinary_index_at` call remains.
    #[test]
    fn the_bounce_geometry_reads_the_cached_extraordinary_index() {
        let lambdas = [420.0, 460.0, 500.0, 540.0, 580.0, 620.0, 660.0, 700.0];
        let material = GemMaterial::by_name("Quartz").expect("built-in material");
        let ctx = RayMaterialContext {
            material: &material,
            lambdas,
            hero_idx: 2,
            c_axis: Vec3::Y,
            is_anisotropic: true,
            enable_internal_mode_coupling: false,
        };
        let mut cache = build_ray_wavelength_cache(&ctx);
        for (k, slot) in cache.n_e_ch.iter_mut().enumerate() {
            *slot += 0.01_f32.mul_add(k as f32, 0.25);
        }
        let geo = compute_bounce_refraction_geometry(
            &ctx,
            &cache,
            Vec3::Z,
            Vec3::new(0.3, 0.1, -1.0).normalize(),
            true,
            true,
        );
        assert_eq!(geo.n_e_hero.to_bits(), cache.n_e_ch[2].to_bits());
        for (k, (got, cached)) in geo.n_e_ch.iter().zip(&cache.n_e_ch).enumerate() {
            assert_eq!(got.to_bits(), cached.to_bits(), "channel {k}");
        }
    }
}

/// The biaxial eigen-solves a bounce shares instead of repeating. The hero mode shared
/// between the Poynting direction and the absorption is tested in `hero_mode.rs`.
#[cfg(test)]
mod biaxial_solve_sharing_tests {
    use super::{super::wavelength_cache::build_ray_wavelength_cache, *};
    use crate::optics::materials::GemMaterial;

    const LAMBDAS: [f32; NUM_CHANNELS] = [420.0, 460.0, 500.0, 540.0, 580.0, 620.0, 660.0, 700.0];

    fn biaxial_material() -> GemMaterial {
        GemMaterial::all_materials()
            .into_iter()
            .find(|m| m.biaxial_delta_beta_alpha.is_some())
            .expect("some built-in material is biaxial")
    }

    /// Inside the stone both modes share the wave normal, so the per-channel index
    /// solve runs once per channel (not twice), and twice per channel when the two wave normals
    /// differ (an entry). The shared result is the one the separate solves give.
    #[test]
    fn biaxial_channel_indices_solve_once_per_channel_for_a_shared_wave_normal() {
        let material = biaxial_material();
        let ctx = RayMaterialContext {
            material: &material,
            lambdas: LAMBDAS,
            hero_idx: 0,
            c_axis: Vec3::Y,
            is_anisotropic: true,
            enable_internal_mode_coupling: false,
        };
        let cache = build_ray_wavelength_cache(&ctx);
        let dir = Vec3::new(0.3, -0.8, 0.2).normalize();
        let other = Vec3::new(-0.5, -0.6, 0.4).normalize();

        let before = BiaxialIndicatrix::wave_index_solves();
        let (a, b) = per_channel_biaxial_indices(&cache, true, dir, dir);
        let shared = BiaxialIndicatrix::wave_index_solves() - before;
        assert_eq!(shared, u32::try_from(NUM_CHANNELS).expect("small"));

        let before = BiaxialIndicatrix::wave_index_solves();
        let _ = per_channel_biaxial_indices(&cache, true, dir, other);
        let split = BiaxialIndicatrix::wave_index_solves() - before;
        assert_eq!(split, 2 * u32::try_from(NUM_CHANNELS).expect("small"));

        for k in 0..NUM_CHANNELS {
            let ind = cache.biaxial_ch[k].expect("a biaxial material has every indicatrix");
            let (slow, fast) = ind.wave_indices(dir);
            assert_eq!(a[k].to_bits(), fast.to_bits(), "mode A, channel {k}");
            assert_eq!(b[k].to_bits(), slow.to_bits(), "mode B, channel {k}");
        }
    }
}
