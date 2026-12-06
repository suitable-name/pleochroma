//! Unit tests for the `refraction` module tree: TIR phase retardation, Fresnel energy
//! conservation (scalar and the uniaxial closed-form CPU wiring), and the
//! polarization-weighted entry-eigenmode selection.

use super::{
    context::{
        BounceContext, BounceRay, BounceState, ExitEvent, ExitSplitCtx, RayMaterialContext,
        UniaxialBounceContext,
    },
    geometry::{BounceRefractionGeometry, compute_bounce_refraction_geometry},
    reflect_refract::{RefractSelection, apply_refract_bounce},
    tir::tir_phase_delta,
    uniaxial_entry::entry_eigenmode_selection,
    uniaxial_internal::{
        HeroInternalSolve, apply_uniaxial_internal_reflect_channels,
        apply_uniaxial_internal_transmit_channels,
    },
    wavelength_cache::build_ray_wavelength_cache,
};
use crate::optics::{
    polarization::{MuellerMatrix, StokesVector},
    raytracer::{
        NUM_CHANNELS,
        environment::EnvironmentSource,
        sampling::{BIREFRINGENT_SPLIT_STREAM, hash_u32},
        uniaxial_fresnel::{self, UniaxialFrame},
    },
};
use glam::Vec3;

#[cfg(test)]
mod tir_phase_retardation_tests {
    use super::*;

    /// The partial-reflection branch applies `tir_phase_delta` (via
    /// `MuellerMatrix::tir_retardation`) to a channel past its own critical angle. This checks
    /// that the delta is nonzero there and turns linear polarization into circular.
    #[test]
    fn tir_phase_delta_is_nonzero_past_critical_angle() {
        // n1 = 2.42 (diamond-like), incidence well past the ~24.4 degree critical angle.
        let n1k = 2.42f32;
        let cos_i = 60.0f32.to_radians().cos();
        let sin_i = 60.0f32.to_radians().sin();
        assert!(
            n1k * sin_i > 1.0,
            "test setup must be past the critical angle"
        );

        let delta = tir_phase_delta(n1k, cos_i, sin_i);
        assert!(
            delta.abs() > 1e-3,
            "TIR phase retardation should be nonzero past the critical angle (got {delta})"
        );

        let tir_matrix = MuellerMatrix::tir_retardation(delta);
        let linear_45 = StokesVector::new(1.0, 0.0, 1.0, 0.0);
        let out = linear_45.apply_matrix(&tir_matrix);
        assert!(
            out.v.abs() > 1e-3,
            "a nonzero TIR phase retardation must convert some linear polarization to circular (V) (got V={})",
            out.v
        );
    }

    /// At exactly grazing incidence the retardation formula must stay finite (no NaN /
    /// Inf) even though several terms blow up in the naive algebra.
    #[test]
    fn tir_phase_delta_is_finite_near_grazing_incidence() {
        let n1k = 2.42f32;
        let cos_i = 0.001f32;
        let sin_i = cos_i.mul_add(-cos_i, 1.0).sqrt();
        let delta = tir_phase_delta(n1k, cos_i, sin_i);
        assert!(
            delta.is_finite(),
            "delta must remain finite near grazing incidence (got {delta})"
        );
    }
}

/// The reflect-vs-transmit `r_unpol` uses the same mode's refractive index as the transmit
/// branch (`apply_refract_channel`). These tests check `R + T == 1` against the Fresnel
/// algebra both sites share (the `[0][0]` entries of `MuellerMatrix::fresnel_*`), at the
/// ordinary and extraordinary index across several incidence angles.
#[cfg(test)]
mod p2_fresnel_energy_conservation_tests {
    use crate::optics::{materials::GemMaterial, polarization::MuellerMatrix};

    #[test]
    fn ordinary_and_extraordinary_indices_each_conserve_energy_at_several_angles() {
        let material = GemMaterial::by_name("Zircon").expect("Zircon must be a built-in material");
        let n_o = material.dispersion.evaluate(589.3);
        let n_e = n_o + material.birefringence_delta;
        assert!(
            (n_o - n_e).abs() > 0.01,
            "test premise: Zircon must be strongly birefringent"
        );

        for n2 in [n_o, n_e] {
            for angle_deg in [0.0f32, 15.0, 30.0, 45.0, 60.0, 75.0] {
                let n1 = 1.0f32; // air -> crystal entry
                let cos_i = angle_deg.to_radians().cos();
                let sin_i = angle_deg.to_radians().sin();
                let eta = n1 / n2;
                let sin2_t = eta * eta * sin_i * sin_i;
                assert!(
                    sin2_t <= 1.0,
                    "air->crystal entry (n1 == 1.0 < n2) should never TIR"
                );
                let cos_t = (1.0 - sin2_t).sqrt();

                // Exactly `apply_partial_fresnel_bounce`'s r_s/r_p (UNCLAMPED -- the
                // selection-probability clamp there is a firefly-mitigation detail of
                // the sampling probability, not part of the underlying Fresnel
                // identity this test checks) and `apply_refract_channel`'s t_s/t_p.
                // The amplitude coefficients themselves have no shared production
                // function to call (they are always inlined at each bounce-dispatch
                // call site) -- what IS shared, and what this test evaluates instead of
                // re-deriving, is the Mueller-matrix construction that turns them into
                // an energy fraction: `MuellerMatrix::fresnel_reflection`/
                // `fresnel_transmission`'s own `[0][0]` ("a") coefficient is exactly
                // R/T for unpolarized incident light. Reading it back through the real
                // matrix constructor (rather than recomputing `0.5*(r_p^2+r_s^2)`
                // inline) means a sign or algebra bug in the production Mueller matrix
                // itself would fail this test, not just a bug in a hand-rolled copy of
                // the same formula.
                let r_s =
                    f32::mul_add(n2, -cos_t, n1 * cos_i) / f32::mul_add(n2, cos_t, n1 * cos_i);
                let r_p =
                    f32::mul_add(n1, -cos_t, n2 * cos_i) / f32::mul_add(n1, cos_t, n2 * cos_i);
                let t_s = (2.0 * n1 * cos_i) / f32::mul_add(n2, cos_t, n1 * cos_i);
                let t_p = (2.0 * n1 * cos_i) / f32::mul_add(n1, cos_t, n2 * cos_i);

                let m_r = MuellerMatrix::fresnel_reflection(r_s, r_p);
                let m_t = MuellerMatrix::fresnel_transmission(n1, n2, cos_i, cos_t, t_s, t_p);
                let r_unpol = m_r.col(0)[0];
                let t_unpol = m_t.col(0)[0];

                assert!(
                    (r_unpol + t_unpol - 1.0).abs() < 1e-6,
                    "M_R[0][0] + M_T[0][0] should equal 1 at n2={n2}, angle={angle_deg} deg \
                     (R={r_unpol}, T={t_unpol}, R+T={})",
                    r_unpol + t_unpol
                );
            }
        }
    }
}

/// Energy conservation through the ACTUAL
/// CPU wiring `apply_uniaxial_internal_bounce` dispatches to --
/// `apply_uniaxial_internal_reflect_channels` and `apply_uniaxial_internal_transmit_
/// channels` -- not just the closed-form solver in isolation (already covered, at
/// looser tolerance, by `uniaxial_fresnel::tests::
/// internal_exit_energy_conservation_holds_including_tir`).
#[cfg(test)]
mod p2_uniaxial_internal_wiring_energy_conservation_tests {
    use super::*;
    use crate::optics::materials::GemMaterial;

    /// For a UNIT incident intensity, undoing each branch's own `1/r_branch` /
    /// `1/(1-r_branch)` importance-sampling division (exactly what a real Monte Carlo
    /// path's expectation does across many samples) and summing the two branches'
    /// deposited intensity must reproduce 1.0 -- `E[reflected] + E[transmitted] ==
    /// incident`, checked at a fixed, arbitrary `r_branch` (the wiring under test does
    /// not know or care what value drove the coin flip that selected it -- both
    /// branches are exercised directly and deterministically here, not sampled) across
    /// at least 6 angles x 3 axis orientations x both incident modes.
    ///
    /// The sweep reaches past zircon's critical angle (about 31 degrees): from 35 degrees
    /// on the transmitted share is 0 and the reflected share 1, which the sum still has to
    /// reproduce (every `r_branch` value swept below is a fixed stand-in, not derived from
    /// the hero's own reflectance; the closed-form solver's own TIR-inclusive
    /// conservation is also covered, at a looser tolerance, by
    /// `internal_exit_energy_conservation_holds_including_tir`); swept across
    /// `r_branch` in `[0.2, 0.5, 0.83]`: a fixed 0.5 cannot tell the two branches'
    /// `1/r_branch` and `1/(1-r_branch)` divisions from a swapped pair. The worst error over
    /// the sweep is about `4e-7` in f32; the assertion allows `5e-6` for unrelated rounding.
    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "the empty-arena/disabled `ExitSplitCtx` this test's \
                  `apply_uniaxial_internal_transmit_channels` call requires \
                  (splitting itself is irrelevant to this test's own energy-conservation \
                  sweep, which only reads the hero channel -- see that setup's own \
                  comment) adds to an already-long sweep body"
    )]
    fn uniaxial_internal_bounce_wiring_conserves_energy_at_exit_interface() {
        let zircon = GemMaterial::by_name("Zircon").expect("Zircon must be a built-in material");
        let n_o = zircon.dispersion.evaluate(589.3);
        let n_e = zircon.extraordinary_index_at(589.3, n_o);
        let lambdas = [589.3f32; NUM_CHANNELS];

        let axes = [Vec3::X, Vec3::Y, Vec3::new(0.4, 0.5, 0.767_2).normalize()];
        let mut worst = 0.0f32;
        for r_branch in [0.2f32, 0.5, 0.83] {
            for &c_axis in &axes {
                let ctx = RayMaterialContext {
                    material: &zircon,
                    lambdas,
                    hero_idx: 0,
                    c_axis,
                    is_anisotropic: true,
                    enable_internal_mode_coupling: true,
                };
                for angle_deg in [5.0f32, 15.0, 25.0, 35.0, 45.0, 55.0, 65.0] {
                    let theta = angle_deg.to_radians();
                    let cos_i = theta.cos();
                    let sin_i = theta.sin();
                    let k_hat = Vec3::new(sin_i, 0.0, cos_i);
                    let normal = Vec3::new(0.0, 0.0, -1.0);
                    if k_hat.cross(c_axis).length_squared() < 1e-4 {
                        // Degenerate wave-normal-parallel-to-optic-axis case: handled by
                        // a dedicated exact fallback in `apply_partial_fresnel_bounce`
                        // itself (this wiring is never reached there) -- see that
                        // function's own doc comment.
                        continue;
                    }
                    let frame = UniaxialFrame::build(k_hat, normal, c_axis, cos_i, sin_i);

                    for is_extraordinary in [false, true] {
                        let n_inc = if is_extraordinary {
                            let cos_kc =
                                frame.gamma.mul_add(frame.cos_i, frame.alpha * frame.sin_i);
                            let sin2 = cos_kc.mul_add(-cos_kc, 1.0).max(0.0);
                            1.0 / (cos_kc * cos_kc / (n_o * n_o) + sin2 / (n_e * n_e)).sqrt()
                        } else {
                            n_o
                        };
                        let geo = BounceRefractionGeometry {
                            cos_i,
                            sin_i,
                            n1: n_inc,
                            n2: 1.0,
                            n1_ch: [n_inc; NUM_CHANNELS],
                            n2_ch: [1.0; NUM_CHANNELS],
                            n_o_ch: [n_o; NUM_CHANNELS],
                            n_e_ch: [n_e; NUM_CHANNELS],
                            ..BounceRefractionGeometry::default()
                        };

                        // Matches `apply_uniaxial_internal_bounce`'s own hero-channel
                        // solve (this test's `geo` is uniform across channels, so it is
                        // exactly what channel `ctx.hero_idx` would compute anyway).
                        let sol_hero = uniaxial_fresnel::internal_solve(
                            n_inc,
                            n_o,
                            n_e,
                            c_axis,
                            &frame,
                            !is_extraordinary,
                        );

                        let mut stokes_r = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
                        let mut pdf_r = [1.0f32; NUM_CHANNELS];
                        let ubctx = UniaxialBounceContext {
                            ctx: &ctx,
                            geo: &geo,
                            frame: &frame,
                        };
                        let hero_solve = HeroInternalSolve {
                            hero: ctx.hero_idx,
                            is_extraordinary,
                            sol_hero,
                            r_branch,
                        };
                        let mut state_r = BounceState {
                            stokes: &mut stokes_r,
                            path_pdf: &mut pdf_r,
                        };
                        apply_uniaxial_internal_reflect_channels(&ubctx, &hero_solve, &mut state_r);
                        let mut stokes_t = [StokesVector::unpolarized(1.0); NUM_CHANNELS];
                        let mut pdf_t = [1.0f32; NUM_CHANNELS];
                        // This test reads only `stokes_t[0]` (the hero channel), whose
                        // `direction_matches` is trivially true regardless of splitting
                        // -- no real gem geometry/environment is needed, so an empty
                        // arena and `enabled: false` (the split path is never reached)
                        // keep this test unaffected by the split-transmission
                        // machinery.
                        let empty_soa =
                            crate::simd::PlanesSoA32::from_normals_d(std::iter::empty(), 0);
                        let mut split_radiance_t = [0.0f32; NUM_CHANNELS];
                        let mut exit_ctx = ExitSplitCtx {
                            plane_soa: &empty_soa,
                            tools: &[],
                            environment: EnvironmentSource::Studio {
                                preset: crate::optics::LightingPreset::RingLights,
                                exposure: 1.0,
                                light_yaw: 0.0,
                                light_pitch: 0.85,
                                backdrop: 0.0,
                                surface_glare: 1.0,
                                tray_shadow: None,
                                tray_mirror: None,
                                head_shadow_deg: crate::optics::raytracer::DEFAULT_HEAD_SHADOW_DEG,
                            },
                            studio_rig: None,
                            observer: Vec3::ZERO,
                            split_radiance: &mut split_radiance_t,
                            enabled: false,
                            compat: [u8::MAX; NUM_CHANNELS],
                            split_mis_weight: 1.0,
                            direction_match:
                                crate::optics::raytracer::refraction::DirectionMatch::default(),
                            spectral_bases: lambdas
                                .map(crate::renderer::env_map::SpectralBasis::at),
                        };
                        let mut state_t = BounceState {
                            stokes: &mut stokes_t,
                            path_pdf: &mut pdf_t,
                        };
                        let mut exit_event_t = ExitEvent {
                            exit: &mut exit_ctx,
                            hit_point: Vec3::ZERO,
                        };
                        apply_uniaxial_internal_transmit_channels(
                            &ubctx,
                            &hero_solve,
                            BounceRay { k_hat, normal },
                            &mut state_t,
                            &mut exit_event_t,
                        );

                        let reflected = stokes_r[0].i * r_branch;
                        let transmitted = stokes_t[0].i * (1.0 - r_branch);
                        let err = (reflected + transmitted - 1.0).abs();
                        worst = worst.max(err);
                    }
                }
            }
        }
        println!(
            "uniaxial_internal_bounce_wiring_conserves_energy_at_exit_interface: worst_err={worst}"
        );
        assert!(
            worst < 5e-6,
            "reflected + transmitted power should equal incident power (1.0) through \
             the actual CPU wiring across r_branch in [0.2, 0.5, 0.83], worst_err={worst}"
        );
    }
}

/// [`entry_eigenmode_selection`]'s polarization-weighted probability and eigenmode
/// azimuth.
#[cfg(test)]
mod entry_eigenmode_selection_tests {
    use super::*;

    /// Unpolarized (and negligibly-polarized) light must reduce EXACTLY to a
    /// blanket 50/50 -- i.e. `entry_eigenmode_selection` returns `None`, telling
    /// callers to skip both the weighted draw and the eigenmode projection.
    #[test]
    fn unpolarized_light_returns_none() {
        let c_axis = Vec3::Y;
        let current_plane_normal = Vec3::X;
        let k_hat = Vec3::NEG_Z;
        let stokes = StokesVector::unpolarized(1.0);
        assert!(
            entry_eigenmode_selection(c_axis, current_plane_normal, k_hat, stokes).is_none(),
            "unpolarized light must not be weighted -- it must fall back to flat 50/50"
        );
    }

    /// A degenerate plane of incidence (near-normal incidence, `current_plane_normal`
    /// near zero) must also fall back to `None` regardless of polarization -- there is
    /// no well-defined frame to express `psi_o` in.
    #[test]
    fn degenerate_plane_of_incidence_returns_none() {
        let c_axis = Vec3::Y;
        let current_plane_normal = Vec3::ZERO;
        let k_hat = Vec3::NEG_Z;
        let stokes = StokesVector::new(1.0, 1.0, 0.0, 0.0);
        assert!(entry_eigenmode_selection(c_axis, current_plane_normal, k_hat, stokes).is_none());
    }

    /// Light fully linearly polarized EXACTLY along the ordinary eigenaxis must select
    /// the ordinary mode with probability 1 (`p_o == 1.0`), and its doubled azimuth
    /// must be `(cos, sin) == (1, 0)` (`psi_o == 0` in this frame by construction).
    #[test]
    fn fully_polarized_along_ordinary_axis_gives_p_o_one() {
        let c_axis = Vec3::Y;
        let k_hat = Vec3::NEG_Z;
        // Ordinary eigenaxis for this (k_hat, c_axis) pair is `k_hat x c_axis`,
        // normalized -- here that's exactly +X (see `ordinary_eigen_polarization`'s
        // doc comment). Using it directly as `current_plane_normal` (the Stokes
        // frame's own s_axis) makes psi_o == 0 in this frame by construction.
        let current_plane_normal = Vec3::X;
        let stokes = StokesVector::new(1.0, 1.0, 0.0, 0.0); // fully linear along s_axis
        let (p_o, cos_2psi_o, sin_2psi_o) =
            entry_eigenmode_selection(c_axis, current_plane_normal, k_hat, stokes)
                .expect("polarized light with a well-defined frame must select Some");
        assert!((p_o - 1.0).abs() < 1e-4, "p_o should be ~1.0, got {p_o}");
        assert!((cos_2psi_o - 1.0).abs() < 1e-4, "got {cos_2psi_o}");
        assert!(sin_2psi_o.abs() < 1e-4, "got {sin_2psi_o}");
    }

    /// Light fully linearly polarized PERPENDICULAR to the ordinary eigenaxis (i.e.
    /// along the extraordinary one) must select the ordinary mode with probability 0.
    #[test]
    fn fully_polarized_along_extraordinary_axis_gives_p_o_zero() {
        let c_axis = Vec3::Y;
        let k_hat = Vec3::NEG_Z;
        let current_plane_normal = Vec3::X;
        let stokes = StokesVector::new(1.0, -1.0, 0.0, 0.0); // fully linear along p_axis
        let (p_o, ..) = entry_eigenmode_selection(c_axis, current_plane_normal, k_hat, stokes)
            .expect("polarized light with a well-defined frame must select Some");
        assert!(p_o.abs() < 1e-4, "p_o should be ~0.0, got {p_o}");
    }
}

/// The two properties `apply_refract_channel`'s entry-eigenmode projection relies on, checked
/// by driving `apply_refract_channel` through `apply_refract_bounce` (the only entry point this
/// module can reach). `entry_eigenmode_selection` supplies `p_o` and the azimuth. The projected
/// Stokes vector and mode-dependent intensity are read back from that call:
///
/// 1. The projected Stokes vector `apply_refract_channel` builds for whichever mode is
///    actually selected is fully linearly polarized -- `Q^2 + U^2 == I^2` (up to float
///    error) and `V == 0` -- for BOTH the ordinary and the extraordinary projection, at
///    every `DoP` tested (a non-trivial frame where BOTH `cos_2psi_o` and `sin_2psi_o`
///    are nonzero, not just the axis-aligned special case already covered above).
/// 2. The mode-selection draw is an unbiased estimator of the true polarization-weighted
///    mixture. The per-mode transmittance is the real transmitted intensity read
///    back from two separate (deterministic, not sampled) `apply_refract_channel`
///    calls -- one forcing the ordinary mode, one the extraordinary -- rather than a
///    synthetic stand-in, so this also exercises the real Fresnel-transmission Mueller
///    matrix `apply_channel_transmission_match` applies. A Monte Carlo sweep of the
///    ACTUAL selection formula (`apply_partial_fresnel_bounce`'s own
///    `mode_split_rand < (1.0 - p_o)`, driven by the real `BIREFRINGENT_SPLIT_STREAM`
///    hash) must converge to `p_o*T_o + (1-p_o)*T_e`.
#[cfg(test)]
mod entry_mode_projection_tests {
    use super::*;
    use crate::optics::materials::GemMaterial;

    /// A non-axis-aligned Stokes frame (`s_hat` NOT equal to the ordinary axis, so both
    /// `cos_2psi_o` and `sin_2psi_o` come out nonzero) for an air->Zircon entry, shared
    /// by every `DoP` case below.
    fn oblique_entry_setup() -> (GemMaterial, Vec3, Vec3, Vec3, Vec3) {
        let zircon = GemMaterial::by_name("Zircon").expect("Zircon must be a built-in material");
        let c_axis = Vec3::Y;
        let k_hat = Vec3::NEG_Z;
        let normal = Vec3::Z;
        // Perpendicular to k_hat (lies in the XY plane), but NOT aligned with the
        // ordinary axis (Vec3::X for this (k_hat, c_axis) pair -- see the axis-aligned
        // tests above).
        let current_plane_normal = Vec3::new(0.6, 0.8, 0.0);
        (zircon, c_axis, current_plane_normal, k_hat, normal)
    }

    /// Drives the real `apply_refract_bounce` -> `apply_refract_channel` wiring for one
    /// air->crystal Zircon entry and returns the hero channel's transmitted Stokes
    /// vector. `entry_mode_azimuth2`/`use_extraordinary` are threaded straight through
    /// as `RefractSelection` carries them -- exactly what
    /// `apply_partial_fresnel_bounce`'s own `resolve_entry_mode_selection` would have
    /// computed and passed down; supplied directly here so the test can drive both the
    /// ordinary and extraordinary branch deterministically rather than relying on an
    /// RNG draw to eventually sample each one. Always takes the transmit branch (this
    /// helper never draws the reflect/transmit coin flip itself).
    fn drive_refract_channel(
        material: &GemMaterial,
        c_axis: Vec3,
        k_hat: Vec3,
        normal: Vec3,
        stokes_in: StokesVector,
        use_extraordinary: bool,
        entry_mode_azimuth2: Option<(f32, f32)>,
    ) -> StokesVector {
        let lambdas = [589.3f32; NUM_CHANNELS];
        let ctx = RayMaterialContext {
            material,
            lambdas,
            hero_idx: 0,
            c_axis,
            is_anisotropic: true,
            enable_internal_mode_coupling: true,
        };
        let cache = build_ray_wavelength_cache(&ctx);
        let geo = compute_bounce_refraction_geometry(&ctx, &cache, normal, k_hat, false, false);
        let bctx = BounceContext {
            ctx: &ctx,
            cache: &cache,
            geo: &geo,
        };

        let mut stokes = [stokes_in; NUM_CHANNELS];
        let mut path_pdf = [1.0f32; NUM_CHANNELS];
        let mut state = BounceState {
            stokes: &mut stokes,
            path_pdf: &mut path_pdf,
        };
        // No real gem geometry/environment is needed to read the hero channel's own
        // projected/transmitted Stokes state, so an empty arena and `enabled: false`
        // (the split-exit path is never reached) keep this helper unaffected by the
        // split-transmission machinery -- same rationale as
        // `p2_uniaxial_internal_wiring_energy_conservation_tests`'s own setup above.
        let empty_soa = crate::simd::PlanesSoA32::from_normals_d(std::iter::empty(), 0);
        let mut split_radiance = [0.0f32; NUM_CHANNELS];
        let mut exit_ctx = ExitSplitCtx {
            plane_soa: &empty_soa,
            tools: &[],
            environment: EnvironmentSource::Studio {
                preset: crate::optics::LightingPreset::RingLights,
                exposure: 1.0,
                light_yaw: 0.0,
                light_pitch: 0.85,
                backdrop: 0.0,
                surface_glare: 1.0,
                tray_shadow: None,
                tray_mirror: None,
                head_shadow_deg: crate::optics::raytracer::DEFAULT_HEAD_SHADOW_DEG,
            },
            studio_rig: None,
            observer: Vec3::ZERO,
            split_radiance: &mut split_radiance,
            enabled: false,
            compat: [u8::MAX; NUM_CHANNELS],
            split_mis_weight: 1.0,
            direction_match: crate::optics::raytracer::refraction::DirectionMatch::default(),
            spectral_bases: lambdas.map(crate::renderer::env_map::SpectralBasis::at),
        };
        let mut exit_event = ExitEvent {
            exit: &mut exit_ctx,
            hit_point: Vec3::ZERO,
        };
        let selection = RefractSelection {
            use_extraordinary,
            entry_mode_azimuth2,
        };
        let ray = BounceRay { k_hat, normal };
        // `r_unpol` only rescales by `1/(1-r_unpol)` -- an overall factor that cancels
        // in every ratio/energy-fraction comparison this module makes -- so an
        // arbitrary mid-range value stands in for the real reflect/transmit selection
        // probability (this helper never draws that coin flip; it always takes the
        // transmit branch by construction).
        let _outcome = apply_refract_bounce(
            &bctx,
            0.5,
            ray,
            false,
            selection,
            &mut state,
            &mut exit_event,
        );
        stokes[ctx.hero_idx]
    }

    #[test]
    fn apply_refract_channel_projects_incident_stokes_onto_the_selected_eigenmode() {
        let (zircon, c_axis, current_plane_normal, k_hat, normal) = oblique_entry_setup();
        let psi = 25.0f32.to_radians();
        let (cos_2psi, sin_2psi) = ((2.0 * psi).cos(), (2.0 * psi).sin());

        for dop in [0.05f32, 0.3, 0.6, 0.9, 1.0] {
            let i = 1.0f32;
            let q = i * dop * cos_2psi;
            let u = i * dop * sin_2psi;
            let stokes_in = StokesVector::new(i, q, u, 0.0);
            let (_, cos_2psi_o, sin_2psi_o) =
                entry_eigenmode_selection(c_axis, current_plane_normal, k_hat, stokes_in)
                    .expect("nonzero DoP with a well-defined frame must select Some");

            for use_extraordinary in [false, true] {
                let azimuth2 = Some(if use_extraordinary {
                    (-cos_2psi_o, -sin_2psi_o)
                } else {
                    (cos_2psi_o, sin_2psi_o)
                });
                let out = drive_refract_channel(
                    &zircon,
                    c_axis,
                    k_hat,
                    normal,
                    stokes_in,
                    use_extraordinary,
                    azimuth2,
                );
                assert!(
                    out.v.abs() < 1e-6,
                    "transmitted V must be exactly zero at dop={dop}, \
                     use_extraordinary={use_extraordinary}, got {}",
                    out.v
                );
                let lin_energy = out.q.mul_add(out.q, out.u * out.u);
                assert!(
                    out.i.mul_add(-out.i, lin_energy).abs() < 1e-4,
                    "transmitted Stokes vector must be fully linearly polarized (Q^2+U^2 \
                     == I^2) at dop={dop}, use_extraordinary={use_extraordinary}: I={}, \
                     Q={}, U={}, Q^2+U^2={lin_energy}",
                    out.i,
                    out.q,
                    out.u
                );
            }
        }
    }

    /// The per-channel walk-off of the extraordinary entry transmit reads the real
    /// `n_e(lambda)` (`extraordinary_index_at`), so on a material carrying an e-ray curve
    /// the hero channel's own direction still matches the stored hero direction (both use
    /// the curve) and the deposit survives; a curve-less material reduces bit-exactly to
    /// `n_o + birefringence_delta`.
    #[test]
    fn extraordinary_entry_walk_off_uses_the_real_n_e_curve() {
        let quartz = GemMaterial::by_name("Quartz").expect("Quartz must be a built-in material");
        assert!(
            quartz.uniaxial_extraordinary_dispersion.is_some(),
            "Quartz carries an extraordinary-ray curve"
        );
        let (_, c_axis, current_plane_normal, k_hat, normal) = oblique_entry_setup();
        let stokes_in = StokesVector::new(1.0, 0.5, 0.0, 0.0);
        let (_, cos_2psi_o, sin_2psi_o) =
            entry_eigenmode_selection(c_axis, current_plane_normal, k_hat, stokes_in)
                .expect("nonzero DoP with a well-defined frame must select Some");
        let out = drive_refract_channel(
            &quartz,
            c_axis,
            k_hat,
            normal,
            stokes_in,
            true,
            Some((-cos_2psi_o, -sin_2psi_o)),
        );
        assert!(
            out.i > 0.0,
            "the hero channel's extraordinary transmit must survive its own direction check"
        );

        let zircon = GemMaterial::by_name("Zircon").expect("Zircon must be a built-in material");
        if zircon.uniaxial_extraordinary_dispersion.is_none() {
            let n_o_z = zircon.dispersion.evaluate(589.3);
            assert_eq!(
                zircon.extraordinary_index_at(589.3, n_o_z).to_bits(),
                (n_o_z + zircon.birefringence_delta).to_bits(),
                "a material without an e-ray curve keeps the constant-offset sum bit-exactly"
            );
        }
    }

    /// The mode-selection stream's draw, compared with the mixture `p_o * t_o + (1 - p_o) * t_e`
    /// of the two real per-mode transmitted intensities. The estimate and the target use the same
    /// mixture, so what can fail here is the stream's uniformity and the comparison sense of the
    /// draw, not the weights `p_o` and `t_o` themselves.
    #[test]
    fn mode_selection_draw_is_an_unbiased_estimator_of_the_real_transmitted_intensity() {
        const TRIALS: u32 = 20_000;

        let (zircon, c_axis, current_plane_normal, k_hat, normal) = oblique_entry_setup();
        let psi = 25.0f32.to_radians();
        let (cos_2psi, sin_2psi) = ((2.0 * psi).cos(), (2.0 * psi).sin());

        for dop in [0.05f32, 0.3, 0.6, 0.9, 1.0] {
            let i = 1.0f32;
            let q = i * dop * cos_2psi;
            let u = i * dop * sin_2psi;
            let stokes_in = StokesVector::new(i, q, u, 0.0);
            let (p_o, cos_2psi_o, sin_2psi_o) =
                entry_eigenmode_selection(c_axis, current_plane_normal, k_hat, stokes_in)
                    .expect("nonzero DoP with a well-defined frame must select Some");

            // The REAL per-mode transmitted intensity, read back from two separate
            // (deterministic, not sampled) `apply_refract_channel` calls -- one per
            // mode -- instead of a synthetic stand-in transmittance.
            let t_o = drive_refract_channel(
                &zircon,
                c_axis,
                k_hat,
                normal,
                stokes_in,
                false,
                Some((cos_2psi_o, sin_2psi_o)),
            )
            .i;
            let t_e = drive_refract_channel(
                &zircon,
                c_axis,
                k_hat,
                normal,
                stokes_in,
                true,
                Some((-cos_2psi_o, -sin_2psi_o)),
            )
            .i;
            let target = p_o.mul_add(t_o, (1.0 - p_o) * t_e);

            let mut sum = 0.0f64;
            for bounce in 0..TRIALS {
                // Exactly `apply_partial_fresnel_bounce`'s own draw: same stream, same
                // comparison sense (`mode_split_rand < 1.0 - p_o` selects extraordinary).
                let mode_split_rand = (hash_u32(hash_u32(bounce ^ BIREFRINGENT_SPLIT_STREAM))
                    as f32)
                    / 4_294_967_295.0;
                let use_extraordinary = mode_split_rand < (1.0 - p_o);
                let estimate = if use_extraordinary { t_e } else { t_o };
                sum += f64::from(estimate);
            }
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a Monte Carlo mean in 0..~1 narrowed to f32 for the comparison with the f32 target"
            )]
            let mean = (sum / f64::from(TRIALS)) as f32;
            assert!(
                (mean - target).abs() < 0.01,
                "mode-selection draw should be an unbiased estimator of the real \
                 transmitted-intensity mixture at dop={dop}: p_o={p_o}, target={target}, \
                 Monte Carlo mean={mean} over {TRIALS} trials"
            );
        }
    }
}

#[cfg(test)]
mod directions_match_tests {
    use super::super::{DIRECTION_MATCH_COS_TOL, DIRECTION_MATCH_DISTANCE_SQ, directions_match};
    use glam::Vec3;

    /// A unit direction `mrad` milliradians off +Z.
    fn off_axis(mrad: f32) -> Vec3 {
        let angle = mrad * 1e-3;
        Vec3::new(angle.sin(), 0.0, angle.cos())
    }

    #[test]
    fn the_squared_distance_is_the_cosine_tolerance() {
        // |a - b|^2 = 2 (1 - cos) for unit vectors. The f32 cosine constant is itself 1.3 % off
        // 1 - 1e-6 (it is 17 steps of 2^-24 below 1).
        let from_cosine = 2.0 * (1.0 - f64::from(DIRECTION_MATCH_COS_TOL));
        let relative = (f64::from(DIRECTION_MATCH_DISTANCE_SQ) - from_cosine).abs() / from_cosine;
        assert!(relative < 0.02, "relative difference {relative}");
    }

    #[test]
    fn a_direction_matches_inside_the_tolerance_and_not_outside() {
        // The tolerance is 1.414 mrad.
        let hero = Vec3::Z;
        assert!(directions_match(hero, hero));
        for mrad in [0.1f32, 1.0, 1.40] {
            assert!(directions_match(off_axis(mrad), hero), "{mrad} mrad");
            assert!(
                directions_match(hero, off_axis(mrad)),
                "{mrad} mrad, swapped"
            );
        }
        for mrad in [1.43f32, 2.0, 10.0] {
            assert!(!directions_match(off_axis(mrad), hero), "{mrad} mrad");
        }
        // A channel without a direction and a non-finite one never match.
        assert!(!directions_match(Vec3::ZERO, hero));
        assert!(!directions_match(Vec3::splat(f32::NAN), hero));
    }

    /// The pairs without the hero are tested at the bound of the trace's own rule.
    ///
    /// Three channels 0.5 mrad apart with the middle one as hero: both neighbours match the hero.
    /// The outer two are 1.0 mrad apart, inside the default bound (1.414 mrad) and outside a bound
    /// of 0.7 mrad. Under the tighter rule each outer channel must leave the other's family.
    #[test]
    fn narrow_compat_tests_the_other_pairs_at_the_bound_of_the_rule() {
        use super::super::{DirectionMatch, context::narrow_compat};
        use crate::optics::raytracer::NUM_CHANNELS;

        let mut dirs = [None; NUM_CHANNELS];
        let mut hero_match = [false; NUM_CHANNELS];
        for (channel, mrad) in [(0_usize, 0.0_f32), (1, 0.5), (2, 1.0)] {
            dirs[channel] = Some(off_axis(mrad));
            hero_match[channel] = true;
        }
        let tight = DirectionMatch::Tolerance(0.7e-3 * 0.7e-3);

        let mut compat = [u8::MAX; NUM_CHANNELS];
        narrow_compat(&mut compat, &dirs, 1, hero_match, tight);
        assert_eq!(
            compat[0] & 0b100,
            0,
            "channel 2 left the family of channel 0"
        );
        assert_eq!(
            compat[2] & 0b001,
            0,
            "channel 0 left the family of channel 2"
        );
        assert_eq!(
            compat[0] & 0b011,
            0b011,
            "channel 0 keeps itself and the hero"
        );
        assert_eq!(compat[1] & 0b111, 0b111, "the hero keeps both neighbours");

        let mut compat = [u8::MAX; NUM_CHANNELS];
        narrow_compat(&mut compat, &dirs, 1, hero_match, DirectionMatch::default());
        assert_eq!(
            compat[0] & 0b111,
            0b111,
            "all three share a family at the default bound"
        );
        assert_eq!(
            compat[2] & 0b111,
            0b111,
            "all three share a family at the default bound"
        );
    }
}
