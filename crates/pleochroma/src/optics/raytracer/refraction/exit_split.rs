//! Per-channel exit-event Fresnel transmission and the bounded exit-splitting probe --
//! see [`super`]'s "Exit-event spectral splitting" doc comment for the estimator these
//! support.

use super::{
    R_UNPOL_PDF_MAX, R_UNPOL_PDF_MIN,
    context::{ExitCollect, ExitEvent, ExitSplitCtx},
};
use crate::optics::{
    polarization::{MuellerMatrix, StokesVector},
    raytracer::{
        NUM_CHANNELS,
        camera::Ray,
        environment::{
            effective_light_mis, sample_environment_channel_at_with_basis,
            sample_environment_channels_at_with_bases,
        },
        intersect::leaving_origin,
        intersect_stone::intersect_stone_soa,
    },
    tables::{OpticsTableSet, fresnel_amplitudes},
};
use glam::Vec3;

#[cfg(debug_assertions)]
thread_local! {
    /// Energy `try_split_exit_channel` has dropped on this thread because the exit probe
    /// re-entered the stone. Debug builds only, so a release build pays nothing.
    static TRUNCATED_ENERGY: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

/// Returns and resets the energy [`try_split_exit_channel`] truncated on this thread.
///
/// The exit split does not follow a channel that re-enters the stone. On a concave stone that is
/// common (the far wall of a groove is hit by many exits), so the concave white-furnace test
/// reads this to report the loss apart from its gate. The unit is the dropped channel's
/// transmitted intensity times the `split_mis_weight` the split applies to the radiance it would
/// have added (one unit is one fully transmitted channel sample under no competing technique).
/// Always `0.0` in a release build, where the counter does not exist.
#[cfg(debug_assertions)]
#[doc(hidden)]
#[must_use]
pub fn exit_split_truncated_energy_take() -> f64 {
    TRUNCATED_ENERGY.with(|e| e.replace(0.0))
}

/// Returns `0.0` in release builds, where the exit-split energy counter does not exist.
#[cfg(not(debug_assertions))]
#[doc(hidden)]
#[must_use]
pub const fn exit_split_truncated_energy_take() -> f64 {
    0.0
}

/// Scalar inputs of [`compute_channel_transmission`]: channel k's Fresnel transmission at a
/// refract or exit interface, the computation `super::reflect_refract::apply_refract_channel`
/// runs for a matching direction. The split branch reuses it for a diverging channel.
///
/// That function returns the transmitted Stokes state and channel k's unpolarized reflectance
/// `r_unpol_k`, whose factor the split branch applies to `path_pdf[k]`.
///
/// Declared `pub` in this private module and re-exported `pub(crate)` by `refraction`, so the GPU
/// transport check can build one (`clippy::redundant_pub_crate` flags a `pub(crate)` item here).
pub struct ChannelTransmissionInputs {
    pub n1k: f32,
    pub n2k: f32,
    pub cos_i: f32,
    pub cos_t_k: f32,
    pub r_unpol: f32,
    pub entering_anisotropic: bool,
    pub entry_mode_azimuth2: Option<(f32, f32)>,
    pub incident_stokes_k: StokesVector,
}

/// The unpolarized reflectance `0.5 (r_s^2 + r_p^2)` of one channel, clamped to the shared PDF
/// bounds.
///
/// The one spelling [`compute_channel_transmission`] and [`channel_unpol_reflectance`] share, so
/// the two agree bit for bit.
fn clamped_unpol_reflectance(perpendicular: f32, parallel: f32) -> f32 {
    crate::optics::fresnel::unpolarized_reflectance(perpendicular, parallel)
        .clamp(R_UNPOL_PDF_MIN, R_UNPOL_PDF_MAX)
}

/// Channel k's unpolarized reflectance at a refract or exit interface, clamped: the second
/// value of [`compute_channel_transmission`], for a caller that reads no transmitted state.
pub(super) fn channel_unpol_reflectance(
    tables: Option<&OpticsTableSet>,
    n1k: f32,
    n2k: f32,
    cos_i: f32,
    cos_t_k: f32,
) -> f32 {
    let amplitudes = fresnel_amplitudes(tables, n1k, n2k, cos_i, cos_t_k);
    clamped_unpol_reflectance(amplitudes.r_s, amplitudes.r_p)
}

/// Channel k's transmitted Stokes state at a refract or exit interface and its unpolarized
/// reflectance `r_unpol_k`.
///
/// Re-exported `pub(crate)` by `refraction`: the GPU transport check calls this real function.
pub fn compute_channel_transmission(
    inputs: &ChannelTransmissionInputs,
    tables: Option<&OpticsTableSet>,
) -> (StokesVector, f32) {
    let &ChannelTransmissionInputs {
        n1k,
        n2k,
        cos_i,
        cos_t_k,
        r_unpol,
        entering_anisotropic,
        entry_mode_azimuth2,
        incident_stokes_k,
    } = inputs;
    // From the optics lookup tables when they serve this interface (`tables` is `None` by
    // default); with `tables == None` the closed forms are used, bit for bit.
    let amplitudes = fresnel_amplitudes(tables, n1k, n2k, cos_i, cos_t_k);
    let t_perp_k = amplitudes.t_s;
    let t_par_k = amplitudes.t_p;
    let trans_matrix_k =
        MuellerMatrix::fresnel_transmission(n1k, n2k, cos_i, cos_t_k, t_perp_k, t_par_k);
    let incident_k =
        if entering_anisotropic && let Some((cos_2psi_x, sin_2psi_x)) = entry_mode_azimuth2 {
            let i_k = incident_stokes_k.i;
            StokesVector::new(i_k, i_k * cos_2psi_x, i_k * sin_2psi_x, 0.0)
        } else {
            incident_stokes_k
        };
    let transmitted = incident_k
        .apply_matrix(&trans_matrix_k)
        .scale(1.0 / (1.0 - r_unpol));
    let r_unpol_k = clamped_unpol_reflectance(amplitudes.r_s, amplitudes.r_p);
    (transmitted, r_unpol_k)
}

/// Resolves channel `k`'s own radiance contribution when its Snell-refracted direction
/// at an exit bounce (leaving the gem back into air) diverges from the direction the
/// hero-driven shared path actually took. `path_pdf[k]` is not this function's concern:
/// every non-TIR channel at an exit event gets its own local transmit factor folded
/// into `path_pdf[k]` by the caller before this call, whether or not the split below
/// finds an escaping ray. This function is purely the bounded fan-out mechanism for
/// `split_radiance`, called only for a channel that still carries radiance.
///
/// Callers compute channel k's own Fresnel transmission via
/// [`compute_channel_transmission`] and pass in its intensity, already fully resolved.
/// Only `split_radiance[k]` is written. Bounded to one extra intersection test; it never
/// recurses into the general per-bounce dispatch:
///   - k's own ray escapes the gem (the common case): its contribution is folded
///     directly into `exit.split_radiance[k]` (`transmitted_intensity * env_spectral`,
///     the same product shape `accumulate_miss_radiance` uses for the shared path).
///   - k's own ray instead re-enters the gem (only a concave one, whose
///     cavity it crossed -- the common case there): tracing further is
///     unbounded work this design declines, so nothing is added to `split_radiance` --
///     a pure energy-loss truncation, exactly like hitting `max_bounces` or a Russian
///     roulette kill partway through a sub-path, not a density/pdf event. Unbiased for
///     the same reason the `sin2_t_k > 1.0` TIR-mismatch case in
///     `apply_refract_channel` already is: channel `k`'s true contribution through
///     that longer sub-path is captured by other render samples, the ones that draw
///     `k` itself as hero.
pub(super) fn try_split_exit_channel(
    exit: &mut ExitSplitCtx<'_>,
    hit_point: Vec3,
    k: usize,
    lambda_k: f32,
    dir_k: Vec3,
    transmitted_intensity: f32,
) {
    let probe = Ray {
        origin: leaf_origin(exit, hit_point, dir_k),
        dir: dir_k,
    };
    // The light technique's weight applies to the light-sampled radiance along this
    // channel's own direction (the whole radiance for an HDR map, the sun disc's share for the
    // analytic sun).
    let split_mis_weight = effective_light_mis(
        exit.environment,
        exit.studio.as_ref(),
        exit.observer,
        dir_k,
        exit.split_mis_weight,
    );
    if intersect_stone_soa(probe, exit.plane_soa, exit.plane_soa.len(), exit.tools).is_some() {
        // Bounded re-entry: decline to trace further (energy-loss truncation only). On a
        // concave stone this is the biggest energy risk in transport, so record it.
        #[cfg(debug_assertions)]
        TRUNCATED_ENERGY.with(|e| {
            e.set(e.get() + truncated_energy(transmitted_intensity, split_mis_weight));
        });
        return;
    }
    let env_spectral = sample_environment_channel_at_with_basis(
        exit.environment,
        probe.origin,
        dir_k,
        lambda_k,
        &exit.spectral_bases[k],
        exit.studio.as_ref(),
        exit.observer,
    );
    // `split_mis_weight` is `1.0` outside a transmit-out event with a live incoming NEE
    // carry -- see `ExitSplitCtx::split_mis_weight`'s doc comment -- so this reproduces
    // the unweighted addition exactly whenever no competing light-sampling technique is
    // in play.
    exit.split_radiance[k] = f32::mul_add(
        transmitted_intensity.max(0.0) * split_mis_weight,
        env_spectral,
        exit.split_radiance[k],
    );
}

/// Where the probe and the environment lookup of a leaf along `dir` start: the restart offset
/// past `hit_point`, or past the hull for a direction that runs behind the sharp facet of a
/// rounded edge ([`leaving_origin`]).
fn leaf_origin(exit: &ExitSplitCtx<'_>, hit_point: Vec3, dir: Vec3) -> Vec3 {
    if exit.rounded_edges {
        leaving_origin(hit_point, dir, exit.plane_soa)
    } else {
        hit_point + dir * 1e-4
    }
}

/// The energy [`try_split_exit_channel`] drops for one declined channel: the radiance it would have
/// added is `transmitted_intensity.max(0.0) * split_mis_weight` times the environment, so the
/// counter carries the same weight and the white-furnace add-back restores what was lost.
#[cfg(debug_assertions)]
fn truncated_energy(transmitted_intensity: f32, split_mis_weight: f32) -> f64 {
    f64::from(transmitted_intensity.max(0.0) * split_mis_weight)
}

/// The techniques that leave the gem at this event, as a channel bit mask: those whose channel is
/// not totally reflected (`sin2_t_ch[j] <= 1`). A hero that is totally reflected yields no exit
/// leaf.
pub(super) fn transmitting_techniques(sin2_t_ch: &[f32; NUM_CHANNELS]) -> u8 {
    let mut mask = 0u8;
    for (j, &sin2_t) in sin2_t_ch.iter().enumerate() {
        if sin2_t <= 1.0 {
            mask |= 1u8 << j;
        }
    }
    mask
}

/// The spectral-MIS weight of a collected leaf of channel `channel`.
///
/// `N * path_pdf[hero] / sum_{j in family} path_pdf[j]`, where the family is the techniques that
/// are compatible with `channel` at this event (`compat_c`, bit `j` set) and produce the leaf
/// (`producers`, see [`transmitting_techniques`]; `u8::MAX` for an entry reflection, which every
/// technique produces). A technique that is dead (`path_pdf[j] == 0`) drops out of the sum. Over a
/// chain without sampled branches every density is one and the weight is `N / #family`; summed
/// over the heroes of the family it is exactly one, which makes the estimator unbiased. Zero when
/// the hero is not in the family (the channel left the hero's path, and its radiance is zero).
///
/// Returns 0.0 (the leaf is dropped) when the family density is at most `1e-12`, unlike the 1.0
/// fallback of the comb-sum sites (`physics.md` section 10). The WGSL twin
/// (`08_exit_splitting.wgsl`) returns the same 0.0.
pub fn leaf_mis_weight(
    compat_c: u8,
    path_pdf: &[f32; NUM_CHANNELS],
    hero: usize,
    producers: u8,
) -> f32 {
    let family = compat_c & producers;
    if family & (1u8 << hero) == 0 {
        return 0.0;
    }
    let mut family_pdf = 0.0f32;
    for (j, &pdf) in path_pdf.iter().enumerate() {
        if family & (1u8 << j) != 0 {
            family_pdf += pdf;
        }
    }
    if family_pdf <= 1e-12 {
        return 0.0;
    }
    (NUM_CHANNELS as f32) * path_pdf[hero] / family_pdf
}

/// Puts the densities back to `saved` for every channel that is still alive.
///
/// The collected estimator follows its chain with probability one, so the branch factors a
/// bounce function folded into `path_pdf` are undone; a channel whose density became exactly zero
/// (it cannot transmit where the hero did) stays dead.
pub(super) fn restore_densities(saved: &[f32; NUM_CHANNELS], path_pdf: &mut [f32; NUM_CHANNELS]) {
    for (pdf, &before) in path_pdf.iter_mut().zip(saved) {
        *pdf = if *pdf > 0.0 { before } else { 0.0 };
    }
}

/// The exit leaves of one interior event: per channel its own direction out of the gem and the
/// transmitted intensity, plus what the MIS weight needs.
pub(super) struct ExitLeaves<'a> {
    pub(super) lambdas: &'a [f32; NUM_CHANNELS],
    pub(super) dirs: &'a [Option<Vec3>; NUM_CHANNELS],
    pub(super) intensities: &'a [f32; NUM_CHANNELS],
    pub(super) path_pdf: &'a [f32; NUM_CHANNELS],
    pub(super) hero: usize,
    pub(super) producers: u8,
}

/// Adds every channel's exit leaf to `collect.collected`: its transmitted intensity times the
/// environment along its own direction, times its [`leaf_mis_weight`].
pub(super) fn deposit_exit_leaves(
    event: &ExitEvent<'_, '_>,
    collect: &mut ExitCollect<'_>,
    leaves: &ExitLeaves<'_>,
) {
    if !collect.credit {
        return;
    }
    let exit = &*event.exit;
    for k in 0..NUM_CHANNELS {
        let Some(dir) = leaves.dirs[k] else {
            continue;
        };
        let intensity = leaves.intensities[k].max(0.0);
        if intensity <= 0.0 {
            continue;
        }
        let weight = leaf_mis_weight(
            exit.compat[k],
            leaves.path_pdf,
            leaves.hero,
            leaves.producers,
        );
        if weight <= 0.0 {
            continue;
        }
        let env_spectral = sample_environment_channel_at_with_basis(
            exit.environment,
            leaf_origin(exit, event.hit_point, dir),
            dir,
            leaves.lambdas[k],
            &exit.spectral_bases[k],
            exit.studio.as_ref(),
            exit.observer,
        );
        collect.collected[k] = f32::mul_add(intensity * weight, env_spectral, collect.collected[k]);
    }
}

/// The mirror reflection at an entry: one direction for every channel, and each channel's
/// reflected Stokes state.
pub(super) struct EntryLeaf<'a> {
    pub(super) dir: Vec3,
    pub(super) lambdas: &'a [f32; NUM_CHANNELS],
    pub(super) stokes: &'a [StokesVector; NUM_CHANNELS],
    pub(super) path_pdf: &'a [f32; NUM_CHANNELS],
    pub(super) hero: usize,
}

/// Adds the mirror reflection of an entry to `collect.collected`: each channel's reflected
/// intensity times the environment along the mirror direction, times `collect.entry_leaf_scale`
/// (the surface glare at bounce 0) and its [`leaf_mis_weight`] (every technique produces it).
pub(super) fn deposit_entry_leaf(
    event: &ExitEvent<'_, '_>,
    collect: &mut ExitCollect<'_>,
    leaf: &EntryLeaf<'_>,
) {
    if !collect.credit {
        return;
    }
    let exit = &*event.exit;
    let env_spectral = sample_environment_channels_at_with_bases(
        exit.environment,
        leaf_origin(exit, event.hit_point, leaf.dir),
        leaf.dir,
        leaf.lambdas,
        &exit.spectral_bases,
        exit.studio.as_ref(),
        exit.observer,
    );
    let scale = collect.entry_leaf_scale;
    for (k, (collected, &env)) in collect.collected.iter_mut().zip(&env_spectral).enumerate() {
        let weight = leaf_mis_weight(exit.compat[k], leaf.path_pdf, leaf.hero, u8::MAX);
        let intensity = leaf.stokes[k].intensity() * weight * scale;
        *collected = f32::mul_add(intensity, env, *collected);
    }
}

#[cfg(test)]
mod collect_weight_tests {
    use super::*;
    use crate::{
        optics::raytracer::environment::{
            sample_environment_channel_at, sample_environment_channels_at,
        },
        renderer::env_map::SpectralBasis,
    };

    #[cfg(debug_assertions)]
    #[test]
    fn taking_truncated_exit_energy_clears_the_counter() {
        let dropped = 1.25_f64;
        TRUNCATED_ENERGY.with(|energy| energy.set(dropped));
        assert_eq!(
            exit_split_truncated_energy_take().to_bits(),
            dropped.to_bits()
        );
        assert_eq!(
            exit_split_truncated_energy_take().to_bits(),
            0.0_f64.to_bits()
        );
    }

    #[cfg(not(debug_assertions))]
    #[test]
    fn taking_truncated_exit_energy_is_const_zero_in_release() {
        const TRUNCATED: f64 = exit_split_truncated_energy_take();
        assert_eq!(TRUNCATED.to_bits(), 0.0_f64.to_bits());
    }

    /// With every technique alive and producing the leaf, the weight is one.
    #[test]
    fn full_family_weight_is_one() {
        let pdf = [1.0f32; NUM_CHANNELS];
        for hero in 0..NUM_CHANNELS {
            let w = leaf_mis_weight(u8::MAX, &pdf, hero, u8::MAX);
            assert!((w - 1.0).abs() < 1e-6, "hero {hero}: weight {w}");
        }
    }

    /// Summed over a family's heroes, the weights total `N` (so `sum_j (1/N) * w_j == 1`).
    #[test]
    fn weights_over_a_family_sum_to_the_channel_count() {
        let pdf = [1.0f32; NUM_CHANNELS];
        let family = 0b0001_1110u8;
        let total: f32 = (0..NUM_CHANNELS)
            .filter(|&hero| family & (1u8 << hero) != 0)
            .map(|hero| leaf_mis_weight(family, &pdf, hero, u8::MAX))
            .sum();
        assert!((total - NUM_CHANNELS as f32).abs() < 1e-5, "total {total}");
    }

    /// A technique that is totally reflected here does not produce the leaf: the others share it,
    /// and the reflected hero itself gets none.
    #[test]
    fn a_totally_reflected_technique_leaves_the_family() {
        let pdf = [1.0f32; NUM_CHANNELS];
        let mut sin2_t = [0.5f32; NUM_CHANNELS];
        sin2_t[2] = 1.5;
        let producers = transmitting_techniques(&sin2_t);
        assert_eq!(producers, !(1u8 << 2));
        let w = leaf_mis_weight(u8::MAX, &pdf, 0, producers);
        assert!((w - 8.0 / 7.0).abs() < 1e-6, "weight {w}");
        assert!(leaf_mis_weight(u8::MAX, &pdf, 2, producers).abs() < f32::EPSILON);
    }

    /// A dead technique drops out of the sum, and a hero outside the family gets no weight.
    #[test]
    fn dead_and_foreign_heroes() {
        let mut pdf = [1.0f32; NUM_CHANNELS];
        pdf[1] = 0.0;
        let w = leaf_mis_weight(u8::MAX, &pdf, 0, u8::MAX);
        assert!((w - 8.0 / 7.0).abs() < 1e-6, "weight {w}");
        assert!(leaf_mis_weight(0b0000_0110, &pdf, 0, u8::MAX).abs() < f32::EPSILON);
    }

    /// A studio environment with a lit backdrop, so every direction reads a positive radiance.
    fn lit_studio() -> crate::optics::raytracer::environment::EnvironmentSource<'static> {
        crate::optics::raytracer::environment::EnvironmentSource::Studio {
            preset: crate::optics::LightingPreset::RingLights,
            exposure: 1.0,
            light_yaw: 0.0,
            light_pitch: 0.85,
            backdrop: 1.0,
            surface_glare: 1.0,
            tray_shadow: None,
            tray_mirror: None,
            head_shadow_deg: crate::optics::raytracer::DEFAULT_HEAD_SHADOW_DEG,
            sky_axis: glam::Vec3::Y,
        }
    }

    /// The lights of [`lit_studio`]'s light pose, which a studio lookup needs prebuilt.
    fn lit_studio_lights() -> crate::optics::raytracer::StudioLights {
        lit_studio()
            .studio_lights()
            .expect("lit_studio is a Studio environment")
    }

    /// Whether two leaf radiances agree to a few ULP.
    fn close(got: f32, expected: f32) -> bool {
        (got - expected).abs() <= 1e-6 * expected.abs().max(1.0)
    }

    /// An exit leaf is the transmitted intensity times the environment along the channel's own
    /// direction times `leaf_mis_weight`; a channel without a direction or intensity adds nothing.
    #[test]
    fn deposit_exit_leaves_is_intensity_times_environment_times_weight() {
        let soa = crate::simd::PlanesSoA32::from_normals_d(std::iter::empty(), 0);
        let mut split = [0.0f32; NUM_CHANNELS];
        let lambdas = [450.0f32, 470.0, 490.0, 510.0, 530.0, 550.0, 570.0, 590.0];
        let lights = lit_studio_lights();
        let mut exit_ctx = ExitSplitCtx {
            plane_soa: &soa,
            tools: crate::geometry::tool::PreparedTools::none(),
            environment: lit_studio(),
            studio: Some(lights),
            observer: Vec3::ZERO,
            split_radiance: &mut split,
            enabled: true,
            compat: [u8::MAX; NUM_CHANNELS],
            field_solve_failures: crate::optics::raytracer::FieldSolveFailures::NONE,
            split_mis_weight: 1.0,
            rounded_edges: false,
            direction_match: crate::optics::raytracer::refraction::DirectionMatch::default(),
            spectral_bases: lambdas.map(SpectralBasis::at),
        };
        let event = ExitEvent {
            exit: &mut exit_ctx,
            hit_point: Vec3::ZERO,
        };
        let dir = Vec3::new(0.3, 0.9, 0.1).normalize();
        let mut dirs = [Some(dir); NUM_CHANNELS];
        dirs[5] = None;
        let mut intensities = [0.5f32; NUM_CHANNELS];
        intensities[6] = 0.0;
        let mut path_pdf = [1.0f32; NUM_CHANNELS];
        path_pdf[1] = 0.0;
        let hero = 0;
        let mut collected = [0.0f32; NUM_CHANNELS];
        let mut collect = ExitCollect {
            active: true,
            credit: true,
            entry_leaf_scale: 1.0,
            collected: &mut collected,
        };
        let leaves = ExitLeaves {
            lambdas: &lambdas,
            dirs: &dirs,
            intensities: &intensities,
            path_pdf: &path_pdf,
            hero,
            producers: u8::MAX,
        };
        deposit_exit_leaves(&event, &mut collect, &leaves);
        let weight = leaf_mis_weight(u8::MAX, &path_pdf, hero, u8::MAX);
        assert!((weight - 8.0 / 7.0).abs() < 1e-6, "weight {weight}");
        for k in 0..NUM_CHANNELS {
            let env = sample_environment_channel_at(
                lit_studio(),
                dir * 1e-4,
                dir,
                lambdas[k],
                Some(&lights),
                Vec3::ZERO,
            );
            let expected = if k == 5 || k == 6 {
                0.0
            } else {
                0.5 * weight * env
            };
            assert!(
                close(collected[k], expected),
                "channel {k}: {} vs {expected}",
                collected[k]
            );
        }
        assert!(collected[0] > 0.0, "the lit backdrop must light the leaf");
    }

    /// The entry mirror leaf is each channel's reflected intensity times the environment along the
    /// mirror direction times the glare scale and its weight; `credit == false` deposits nothing.
    #[test]
    fn deposit_entry_leaf_scales_by_glare_and_weight() {
        let soa = crate::simd::PlanesSoA32::from_normals_d(std::iter::empty(), 0);
        let mut split = [0.0f32; NUM_CHANNELS];
        let lambdas = [450.0f32, 470.0, 490.0, 510.0, 530.0, 550.0, 570.0, 590.0];
        let lights = lit_studio_lights();
        let mut exit_ctx = ExitSplitCtx {
            plane_soa: &soa,
            tools: crate::geometry::tool::PreparedTools::none(),
            environment: lit_studio(),
            studio: Some(lights),
            observer: Vec3::ZERO,
            split_radiance: &mut split,
            enabled: true,
            compat: [u8::MAX; NUM_CHANNELS],
            field_solve_failures: crate::optics::raytracer::FieldSolveFailures::NONE,
            split_mis_weight: 1.0,
            rounded_edges: false,
            direction_match: crate::optics::raytracer::refraction::DirectionMatch::default(),
            spectral_bases: lambdas.map(SpectralBasis::at),
        };
        let event = ExitEvent {
            exit: &mut exit_ctx,
            hit_point: Vec3::ZERO,
        };
        let dir = Vec3::new(-0.2, 0.8, 0.4).normalize();
        let stokes = [StokesVector::unpolarized(0.25); NUM_CHANNELS];
        let path_pdf = [1.0f32; NUM_CHANNELS];
        let leaf = EntryLeaf {
            dir,
            lambdas: &lambdas,
            stokes: &stokes,
            path_pdf: &path_pdf,
            hero: 2,
        };
        let mut collected = [0.0f32; NUM_CHANNELS];
        let mut collect = ExitCollect {
            active: true,
            credit: true,
            entry_leaf_scale: 0.5,
            collected: &mut collected,
        };
        deposit_entry_leaf(&event, &mut collect, &leaf);
        let env = sample_environment_channels_at(
            lit_studio(),
            dir * 1e-4,
            dir,
            &lambdas,
            Some(&lights),
            Vec3::ZERO,
        );
        let weight = leaf_mis_weight(u8::MAX, &path_pdf, 2, u8::MAX);
        for k in 0..NUM_CHANNELS {
            let expected = stokes[k].intensity() * weight * 0.5 * env[k];
            assert!(
                close(collected[k], expected),
                "channel {k}: {} vs {expected}",
                collected[k]
            );
        }
        let mut untouched = [0.0f32; NUM_CHANNELS];
        let mut no_credit = ExitCollect {
            active: true,
            credit: false,
            entry_leaf_scale: 0.5,
            collected: &mut untouched,
        };
        deposit_entry_leaf(&event, &mut no_credit, &leaf);
        assert_eq!(untouched, [0.0f32; NUM_CHANNELS]);
    }

    /// A split channel that leaves a rounded edge behind the sharp facet
    /// sees the environment along its own direction, also on a stone with a tool cut into it.
    /// Fails when the probe starts inside the hull and the channel is declined.
    #[test]
    fn a_channel_leaving_behind_the_sharp_facet_is_not_dropped() {
        let planes = crate::geometry::cuts::StandardGemCuts::standard_round_brilliant();
        let soa = crate::optics::raytracer::intersect::build_plane_soa(&planes);
        let dimple = [crate::geometry::tool::ToolPrimitive::ball(
            Vec3::new(0.0, -0.3, 0.0),
            0.1,
        )];
        let tools = crate::geometry::tool::PreparedTools::new(&dimple);
        let lambdas = [450.0f32, 470.0, 490.0, 510.0, 530.0, 550.0, 570.0, 590.0];
        // A point on a facet, found from above, and a direction into the stone from it.
        let above = Ray {
            origin: Vec3::new(0.1, 3.0, 0.1),
            dir: Vec3::NEG_Y,
        };
        let hit = crate::optics::raytracer::intersect_polyhedron(above, &planes)
            .expect("the ray meets the crown");
        let point = above.origin + hit.t * above.dir;
        let dir = Vec3::NEG_Y;
        let mut split = [0.0f32; NUM_CHANNELS];
        let mut exit_ctx = ExitSplitCtx {
            plane_soa: &soa,
            tools: &tools,
            environment: lit_studio(),
            studio: Some(lit_studio_lights()),
            observer: Vec3::ZERO,
            split_radiance: &mut split,
            enabled: true,
            compat: [u8::MAX; NUM_CHANNELS],
            field_solve_failures: crate::optics::raytracer::FieldSolveFailures::NONE,
            split_mis_weight: 1.0,
            rounded_edges: true,
            direction_match: crate::optics::raytracer::refraction::DirectionMatch::default(),
            spectral_bases: lambdas.map(SpectralBasis::at),
        };
        try_split_exit_channel(&mut exit_ctx, point, 0, 550.0, dir, 0.5);
        let env = sample_environment_channel_at(
            lit_studio(),
            leaving_origin(point, dir, &soa),
            dir,
            550.0,
            Some(&lit_studio_lights()),
            Vec3::ZERO,
        );
        assert!(env > 0.0, "premise: the studio is lit below");
        assert!(close(split[0], 0.5 * env), "{} vs {}", split[0], 0.5 * env);
    }

    /// The densities come back for every live channel; a channel that died stays dead.
    #[test]
    fn restore_densities_keeps_the_dead_dead() {
        let saved = [1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        let mut now = [0.5f32; NUM_CHANNELS];
        now[3] = 0.0;
        restore_densities(&saved, &mut now);
        assert_eq!(now, [1.0, 2.0, 3.0, 0.0, 5.0, 6.0, 7.0, 8.0]);
    }

    /// The truncation counter weighs a declined channel by the same `split_mis_weight`
    /// the split applies to the radiance it would have added, so the furnace add-back restores
    /// the energy that was actually lost (a weight of one reproduces the plain intensity).
    #[cfg(debug_assertions)]
    #[test]
    fn the_truncation_counter_carries_the_split_mis_weight() {
        let planes = crate::geometry::cuts::StandardGemCuts::standard_round_brilliant();
        let soa = crate::optics::raytracer::intersect::build_plane_soa(&planes);
        let lambdas = [450.0f32, 470.0, 490.0, 510.0, 530.0, 550.0, 570.0, 590.0];
        // From above the table, straight down: the probe enters the stone, so the split declines.
        let hit_point = Vec3::new(0.0, 3.0, 0.0);
        let dir = Vec3::new(0.0, -1.0, 0.0);
        let _ = exit_split_truncated_energy_take();
        for (weight, intensity, expected) in [(1.0f32, 0.5f32, 0.5f64), (0.25, 0.5, 0.125)] {
            let mut split = [0.0f32; NUM_CHANNELS];
            let mut exit_ctx = ExitSplitCtx {
                plane_soa: &soa,
                tools: crate::geometry::tool::PreparedTools::none(),
                environment: lit_studio(),
                studio: Some(lit_studio_lights()),
                observer: Vec3::ZERO,
                split_radiance: &mut split,
                enabled: true,
                compat: [u8::MAX; NUM_CHANNELS],
                field_solve_failures: crate::optics::raytracer::FieldSolveFailures::NONE,
                split_mis_weight: weight,
                rounded_edges: false,
                direction_match: crate::optics::raytracer::refraction::DirectionMatch::default(),
                spectral_bases: lambdas.map(SpectralBasis::at),
            };
            try_split_exit_channel(&mut exit_ctx, hit_point, 0, 550.0, dir, intensity);
            assert_eq!(
                split, [0.0f32; NUM_CHANNELS],
                "a declined channel adds no radiance"
            );
            let truncated = exit_split_truncated_energy_take();
            assert!(
                (truncated - expected).abs() < 1e-12,
                "weight {weight}: counter {truncated}, expected {expected}"
            );
        }
    }
}
