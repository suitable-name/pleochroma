//! Polarization projection for ground facets, and (test builds only) the analytical uniaxial
//! entry oracle in [`oracle`].

use crate::optics::{birefringence::BirefringenceParams, polarization::StokesVector};
use glam::Vec3;

/// Polarization-weighted probability that the uniaxial ordinary eigenmode is the
/// physically correct label for this bounce's shared hero-driven path, together with
/// that eigenmode's own doubled polarization azimuth (`cos(2*psi_o)`, `sin(2*psi_o)`)
/// expressed in the same `(s, p)` Stokes frame `current_plane_normal` establishes
/// (`s_axis == current_plane_normal`, `p_axis == k_hat x s_axis`, matching
/// `MuellerMatrix::fresnel_reflection`/`fresnel_transmission`).
///
/// `p_o = 1/2 * (1 + DoP_linear * cos(2*(psi - psi_o)))`, where `psi` is the incident
/// Stokes state's own polarization azimuth and `DoP_linear = sqrt(Q^2+U^2)/I` -- the
/// physical energy fraction Malus's law puts into the ordinary eigenmode for a
/// partially linearly polarized beam (the unpolarized remainder splits 50/50; the
/// polarized remainder follows `cos^2(psi-psi_o)`). Circular polarization does not
/// bias the split between two linear eigenmodes, so `V` plays no role. Expanded
/// directly in `Q`/`U` rather than via `psi`/`DoP_linear` intermediates, which also
/// makes `p_o` reduce to exactly 0.5 for unpolarized light with no separate branch.
/// `cos(2*psi_o)`/`sin(2*psi_o)` come from `o_hat`'s components in the local
/// `(s_hat, p_hat)` basis via the double-angle identities `cos(2x) = s^2 - p^2`,
/// `sin(2x) = 2*s*p`, avoiding an `atan2`/half-angle round-trip.
///
/// Returns `None` (fall back to a flat 50/50 draw, no eigenmode projection) whenever
/// there isn't enough signal to weight the draw meaningfully: `i` negligibly small, a
/// degenerate plane of incidence (`current_plane_normal` near zero, near-normal
/// incidence), or negligible linear polarization (`q`/`u` both near zero). Callers also
/// skip this entirely for a biaxial material -- `ordinary_eigen_polarization` is
/// uniaxial-only -- keeping a biaxial entry at a blanket 50/50 unconditionally.
#[must_use]
pub fn entry_eigenmode_selection(
    c_axis: Vec3,
    current_plane_normal: Vec3,
    k_hat: Vec3,
    hero_stokes: StokesVector,
) -> Option<(f32, f32, f32)> {
    if hero_stokes.i <= 1e-7 || current_plane_normal.length_squared() <= 1e-6 {
        return None;
    }
    let (q, u) = (hero_stokes.q, hero_stokes.u);
    if q.mul_add(q, u * u) <= 1e-12 {
        return None;
    }
    let o_hat = BirefringenceParams::ordinary_eigen_polarization(k_hat, c_axis);
    // `current_plane_normal` is already unit and exactly perpendicular to `k_hat`
    // (`k_hat.cross(normal)`, normalized) -- no re-orthogonalization needed.
    let s_hat = current_plane_normal;
    let p_hat = k_hat.cross(s_hat);
    let s_comp = o_hat.dot(s_hat);
    let p_comp = o_hat.dot(p_hat);
    let cos_2psi_o = s_comp.mul_add(s_comp, -(p_comp * p_comp));
    let sin_2psi_o = 2.0 * s_comp * p_comp;
    let p_o = (0.5 + 0.5 * q.mul_add(cos_2psi_o, u * sin_2psi_o) / hero_stokes.i).clamp(0.0, 1.0);
    Some((p_o, cos_2psi_o, sin_2psi_o))
}

/// The closed-form uniaxial entry bounce, the CPU oracle of the WGSL entry event. No
/// production path calls it (the dispatcher takes the crystal boundary solve); the solve-sharing
/// tests and the shader parity pins read it, so it exists in test builds only.
#[cfg(test)]
pub(super) mod oracle {
    use super::super::{
        ExactExtra, R_UNPOL_PDF_MAX, R_UNPOL_PDF_MIN, R_UNPOL_SELECT_MAX, R_UNPOL_SELECT_MIN,
        context::{
            BounceRay, BounceState, ExitCollect, ExitEvent, ExitSplitCtx, RngDraw,
            UniaxialBounceContext, narrow_compat,
        },
        direction_matches,
        exit_split::{EntryLeaf, deposit_entry_leaf, restore_densities},
        geometry::snell_sin2_t,
    };
    use crate::optics::{
        birefringence::BirefringenceParams,
        polarization::StokesVector,
        raytracer::{
            NUM_CHANNELS,
            sampling::{
                BIREFRINGENT_SPLIT_STREAM, FRESNEL_BRANCH_STREAM, split_selects_extraordinary,
                unit_draw,
            },
            uniaxial_fresnel::{self, entry::EntryPolarizationSolution},
        },
    };
    use glam::Vec3;

    /// The isotropic-air -> uniaxial-crystal entry bounce, via the closed-form `uniaxial_fresnel`
    /// solver, for `entering_anisotropic && !geo.is_biaxial`. Called from
    /// `apply_partial_fresnel_bounce`.
    ///
    /// The transmitted direction comes from the Snell and walk-off geometry of
    /// `compute_bounce_refraction_geometry`; only the Fresnel amplitudes and polarization are
    /// solved here.
    ///
    /// # Reflect vs. transmit, and mode selection
    ///
    /// `r_branch` is the hero's own unpolarized-average total reflectance from the full
    /// coupled Jones solution (`jones_to_mueller(...).col(0)[0]`) -- used only to draw the
    /// reflect/transmit branch, never to weight the actual contribution. If transmitting,
    /// `p_o_hero` is the hero's true Poynting-weighted ordinary-mode power fraction
    /// (`uniaxial_fresnel::mode_power`, fed the hero's actual Stokes state): it already
    /// incorporates both the incident polarization's alignment with each mode's eigenaxis
    /// and that mode's own transmission efficiency in one physically exact quantity.
    /// Reduces to 50/50 only where the geometry actually makes it symmetric (e.g. optic
    /// axis along the surface normal) -- see `mode_power`'s own doc comment.
    ///
    /// Each channel's deposited transmitted intensity is `P_mode(stokes[k]) /
    /// p_mode_hero_frac` (standard importance-sampling `target / p_sample`, unbiased for
    /// any valid `p_sample`), polarized along the drawn mode's own eigenaxis (`o_hat`/
    /// `e_hat`, always real -- an entry interface's transmitted side never evanesces).
    ///
    /// # Exit collection
    ///
    /// With `collect` the event draws no reflect-vs-transmit branch: the mirror reflection is
    /// collected as a leaf at once and the path takes the transmit branch undivided
    /// ([`apply_uniaxial_entry_collect`]). The mode draw is the same in both. `None` is the branching
    /// estimator, bit for bit.
    pub(in super::super) fn apply_uniaxial_entry_bounce(
        ubctx: &UniaxialBounceContext<'_, '_>,
        ray: BounceRay,
        rng: RngDraw,
        state: &mut BounceState<'_>,
        exit_event: &mut ExitEvent<'_, '_>,
        collect: Option<&mut ExitCollect<'_>>,
    ) -> (Vec3, Vec3, bool, Option<bool>) {
        let (ctx, geo, frame) = (ubctx.ctx, ubctx.geo, ubctx.frame);
        let BounceRay { k_hat, normal } = ray;
        let RngDraw { rng_seed, bounce } = rng;

        let hero = ctx.hero_idx;
        let c_axis = ctx.c_axis;
        let n_ord_hero = geo.n_o_ch[hero];
        let n_ext_hero = geo.n_e_ch[hero];

        // `k_hat` here always satisfies `k_hat.cross(c_axis).length_squared() > 1e-6`: the
        // dispatcher (`dispatch::try_dispatch_uniaxial_bounce`) sends a wave normal parallel to
        // the optic axis, where the closed-form system is singular, to the scalar fallback in
        // `apply_partial_fresnel_bounce`, the same path the GPU takes.
        //
        // Built once per bounce and shared by the hero's branch-decision solve and every
        // channel's solve. `n1 == 1.0` at an air->crystal entry, so it is the same for all;
        // see `EntryIncidenceFrame`.
        let inc_frame = uniaxial_fresnel::entry_incidence_frame(1.0, frame);
        let hero_pair = uniaxial_fresnel::entry_solve_pair_with_incidence(
            &inc_frame, 1.0, n_ord_hero, n_ext_hero, c_axis, frame,
        );
        let (sol_perp_hero, sol_par_hero) = &hero_pair;
        let solves = EntrySolves {
            inc_frame: &inc_frame,
            hero: &hero_pair,
            all: None,
        };
        let reflect_mueller_hero = uniaxial_fresnel::jones_to_mueller(
            sol_perp_hero.r_s,
            sol_par_hero.r_s,
            sol_perp_hero.r_p,
            sol_par_hero.r_p,
        );
        let r_branch = reflect_mueller_hero.col(0)[0].clamp(R_UNPOL_SELECT_MIN, R_UNPOL_SELECT_MAX);

        // Amplitude-1 isotropic-mode intrinsic flux (`FrameMode::flux`'s own 0.5 time-average
        // factor included) -- shared by every channel at entry (`n1 == 1.0` for air,
        // `frame.cos_i` is the hero-driven shared geometry every channel's own solve also
        // uses), so computed once here rather than re-derived per `mode_power` call.
        let inc_flux = 0.5 * frame.cos_i;
        let raw_ord = uniaxial_fresnel::mode_power(
            sol_perp_hero.t_o,
            sol_par_hero.t_o,
            sol_perp_hero.flux_o,
            inc_flux,
            state.stokes[hero],
        );
        let raw_ext = uniaxial_fresnel::mode_power(
            sol_perp_hero.t_e,
            sol_par_hero.t_e,
            sol_perp_hero.flux_e,
            inc_flux,
            state.stokes[hero],
        );
        let p_o_hero = (raw_ord / (raw_ord + raw_ext).max(1e-12))
            .clamp(R_UNPOL_SELECT_MIN, R_UNPOL_SELECT_MAX);
        let mode_split_rand = unit_draw(rng_seed, bounce, BIREFRINGENT_SPLIT_STREAM);
        let use_extraordinary = split_selects_extraordinary(mode_split_rand, p_o_hero);
        let p_mode_hero_frac = if use_extraordinary {
            1.0 - p_o_hero
        } else {
            p_o_hero
        };

        // Geometry: the same Snell helper as apply_refract_bounce's own non-biaxial branch.
        let n2_hero_dir = if use_extraordinary {
            geo.n2
        } else {
            geo.n_o_hero
        };
        let eta_dir = geo.n1 / n2_hero_dir;
        let sin2_t_dir = snell_sin2_t(eta_dir, geo.cos_i).min(1.0);
        let cos_t_dir = (1.0 - sin2_t_dir).max(0.0).sqrt();
        let refr_wave_dir =
            (eta_dir * k_hat + f32::mul_add(eta_dir, geo.cos_i, -cos_t_dir) * normal).normalize();
        let final_refr_dir = if use_extraordinary {
            BirefringenceParams::extraordinary_poynting_dir(
                refr_wave_dir,
                c_axis,
                geo.n_o_hero,
                geo.n_e_hero,
            )
        } else {
            refr_wave_dir
        };
        // `o_hat`/`e_hat` are only guaranteed perpendicular to `refr_wave_dir` (the
        // transmitted wave normal), not to `k_hat` (the incident one) -- a `p_axis` of the frame
        // would be built from `k_hat`, so projecting a mode direction onto it directly would lose
        // information whenever Snell's law bends the ray. `s_axis` is shared between the
        // incident and transmitted sides (Snell coplanarity), so
        // `p_axis_transmitted = refr_wave_dir x s_axis` is the correct partner axis, and
        // `refr_wave_dir` is exactly the axis `current_k` becomes for the next bounce's
        // own rotation.
        let p_axis_transmitted = refr_wave_dir.cross(frame.s_axis);

        let mode = EntryTransmitMode {
            use_extraordinary,
            final_refr_dir,
            p_axis_transmitted,
            p_mode_hero_frac,
            inc_flux,
            r_branch,
        };
        if let Some(collect) = collect {
            apply_uniaxial_entry_collect(ubctx, &solves, ray, &mode, state, (exit_event, collect));
            return (refr_wave_dir, final_refr_dir, true, Some(use_extraordinary));
        }

        let rng_bounce = unit_draw(rng_seed, bounce, FRESNEL_BRANCH_STREAM);

        if rng_bounce < r_branch {
            apply_uniaxial_entry_reflect_channels(ubctx, &solves, r_branch, state);
            let new_k = k_hat - 2.0 * k_hat.dot(normal) * normal;
            (new_k, new_k, false, None)
        } else {
            apply_uniaxial_entry_transmit_channels(
                ubctx,
                &solves,
                ray,
                &mode,
                state,
                exit_event.exit,
            );
            (refr_wave_dir, final_refr_dir, true, Some(use_extraordinary))
        }
    }

    /// The exit-collection entry event: the mirror reflection becomes a leaf, the transmit branch
    /// continues undivided.
    ///
    /// The reflect loop runs on a copy of the Stokes states with `r_branch = 1`, so its result is each
    /// channel's own `R_k`-weighted state with nothing divided out; [`deposit_entry_leaf`] adds that
    /// times the environment along the mirror direction (every technique produces the reflection, so
    /// the MIS weight is the plain family weight). The transmit loop then runs on the real state with
    /// `r_branch = 0`, which is the same loop with `1 / (1 - r_branch) == 1`; the branch factors it
    /// folded into `path_pdf` are undone ([`restore_densities`]) because this estimator follows its
    /// chain with probability one. Collection runs only for a stone without tools, so the mirror leaf
    /// cannot re-enter the stone.
    #[cfg(test)]
    fn apply_uniaxial_entry_collect(
        ubctx: &UniaxialBounceContext<'_, '_>,
        solves: &EntrySolves<'_>,
        ray: BounceRay,
        mode: &EntryTransmitMode,
        state: &mut BounceState<'_>,
        (exit_event, collect): (&mut ExitEvent<'_, '_>, &mut ExitCollect<'_>),
    ) {
        let ctx = ubctx.ctx;
        let BounceRay { k_hat, normal } = ray;
        // Both loops read every channel's solve: one solve per channel serves them both.
        let all: [EntryPair; NUM_CHANNELS] = std::array::from_fn(|k| solves.channel_pair(ubctx, k));
        let solves = &EntrySolves {
            all: Some(&all),
            ..*solves
        };
        let mut leaf_stokes = *state.stokes;
        let mut leaf_pdf = *state.path_pdf;
        apply_uniaxial_entry_reflect_channels(
            ubctx,
            solves,
            1.0,
            &mut BounceState {
                stokes: &mut leaf_stokes,
                path_pdf: &mut leaf_pdf,
                hero_mode: &mut None,
            },
        );
        deposit_entry_leaf(
            exit_event,
            collect,
            &EntryLeaf {
                dir: k_hat - 2.0 * k_hat.dot(normal) * normal,
                lambdas: &ctx.lambdas,
                stokes: &leaf_stokes,
                path_pdf: state.path_pdf,
                hero: ctx.hero_idx,
            },
        );
        let saved = *state.path_pdf;
        let undivided = EntryTransmitMode {
            r_branch: 0.0,
            ..*mode
        };
        apply_uniaxial_entry_transmit_channels(
            ubctx,
            solves,
            ray,
            &undivided,
            state,
            exit_event.exit,
        );
        restore_densities(&saved, state.path_pdf);
    }

    /// One entry pair: the closed-form solution for an incident `s` wave and for a `p` wave.
    #[cfg(test)]
    type EntryPair = (EntryPolarizationSolution, EntryPolarizationSolution);

    /// The entry solves of one bounce, so no channel's pair is solved twice.
    ///
    /// `inc_frame` is the caller's already-built [`EntryIncidenceFrame`] -- see that type's own doc
    /// comment. `hero` is the hero channel's pair, solved to decide the branch. `all`, when the
    /// caller has solved every channel, holds every channel's pair.
    #[cfg(test)]
    #[derive(Clone, Copy)]
    struct EntrySolves<'a> {
        inc_frame: &'a uniaxial_fresnel::EntryIncidenceFrame,
        hero: &'a EntryPair,
        all: Option<&'a [EntryPair; NUM_CHANNELS]>,
    }

    impl EntrySolves<'_> {
        /// Channel `k`'s pair, from the solves in hand or solved here.
        fn channel_pair(&self, ubctx: &UniaxialBounceContext<'_, '_>, k: usize) -> EntryPair {
            if let Some(all) = self.all {
                return all[k];
            }
            let (ctx, geo) = (ubctx.ctx, ubctx.geo);
            if k == ctx.hero_idx {
                return *self.hero;
            }
            uniaxial_fresnel::entry_solve_pair_with_incidence(
                self.inc_frame,
                1.0,
                geo.n_o_ch[k],
                geo.n_e_ch[k],
                ctx.c_axis,
                ubctx.frame,
            )
        }
    }

    /// The reflect branch's per-channel loop, split out of [`apply_uniaxial_entry_bounce`] for
    /// its function-length lint.
    #[cfg(test)]
    fn apply_uniaxial_entry_reflect_channels(
        ubctx: &UniaxialBounceContext<'_, '_>,
        solves: &EntrySolves<'_>,
        r_branch: f32,
        state: &mut BounceState<'_>,
    ) {
        let stokes = &mut *state.stokes;
        let path_pdf = &mut *state.path_pdf;
        for k in 0..NUM_CHANNELS {
            let (sol_perp_k, sol_par_k) = solves.channel_pair(ubctx, k);
            let mueller_k = uniaxial_fresnel::jones_to_mueller(
                sol_perp_k.r_s,
                sol_par_k.r_s,
                sol_perp_k.r_p,
                sol_par_k.r_p,
            );
            let r_unpol_k = mueller_k.col(0)[0].clamp(R_UNPOL_PDF_MIN, R_UNPOL_PDF_MAX);
            stokes[k] = stokes[k].apply_matrix(&mueller_k).scale(1.0 / r_branch);
            path_pdf[k] *= r_unpol_k;
        }
    }

    /// Unpolarized entry-transmit density `1 - R_unpol` of one channel's entry pair, clamped to the
    /// shared PDF bounds.
    #[cfg(test)]
    fn entry_transmit_unpol_density((sol_perp_k, sol_par_k): &EntryPair) -> f32 {
        let mueller_k = uniaxial_fresnel::jones_to_mueller(
            sol_perp_k.r_s,
            sol_par_k.r_s,
            sol_perp_k.r_p,
            sol_par_k.r_p,
        );
        (1.0 - mueller_k.col(0)[0]).clamp(R_UNPOL_PDF_MIN, R_UNPOL_PDF_MAX)
    }

    /// The resolved transmit-branch outcome of [`apply_uniaxial_entry_bounce`], passed to
    /// [`apply_uniaxial_entry_transmit_channels`], whose per-channel loop does the
    /// chromatic-termination geometry check and the closed-form mode-power deposit.
    #[cfg(test)]
    #[derive(Clone, Copy)]
    struct EntryTransmitMode {
        use_extraordinary: bool,
        final_refr_dir: Vec3,
        p_axis_transmitted: Vec3,
        p_mode_hero_frac: f32,
        inc_flux: f32,
        r_branch: f32,
    }

    /// The transmitted direction of channel `k` and the index that sets it, or `None` when the
    /// channel is totally reflected. Chromatic-termination geometry: `apply_refract_channel`'s own
    /// formula, with `geo.n2_ch[k]` (the channel's own effective extraordinary index) used for the
    /// direction check only.
    #[cfg(test)]
    fn channel_entry_dir(
        ubctx: &UniaxialBounceContext<'_, '_>,
        ray: BounceRay,
        use_extraordinary: bool,
        k: usize,
    ) -> Option<(Vec3, f32)> {
        let geo = ubctx.geo;
        let BounceRay { k_hat, normal } = ray;
        let n_ord_k = geo.n_o_ch[k];
        let n2k_dir = if use_extraordinary {
            geo.n2_ch[k]
        } else {
            n_ord_k
        };
        let sin2_t_k = snell_sin2_t(geo.n1 / n2k_dir, geo.cos_i);
        if sin2_t_k > 1.0 {
            return None;
        }
        let cos_t_k = (1.0 - sin2_t_k).max(0.0).sqrt();
        let eta_dir_k = geo.n1 / n2k_dir;
        let refr_wave_dir_k =
            (eta_dir_k * k_hat + f32::mul_add(eta_dir_k, geo.cos_i, -cos_t_k) * normal).normalize();
        let final_dir_k = if use_extraordinary {
            BirefringenceParams::extraordinary_poynting_dir(
                refr_wave_dir_k,
                ubctx.ctx.c_axis,
                n_ord_k,
                geo.n_e_ch[k],
            )
        } else {
            refr_wave_dir_k
        };
        Some((final_dir_k, n2k_dir))
    }

    #[cfg(test)]
    fn apply_uniaxial_entry_transmit_channels(
        ubctx: &UniaxialBounceContext<'_, '_>,
        solves: &EntrySolves<'_>,
        ray: BounceRay,
        mode: &EntryTransmitMode,
        state: &mut BounceState<'_>,
        exit: &mut ExitSplitCtx<'_>,
    ) {
        let (ctx, geo, frame) = (ubctx.ctx, ubctx.geo, ubctx.frame);
        let &EntryTransmitMode {
            use_extraordinary,
            final_refr_dir,
            p_axis_transmitted,
            p_mode_hero_frac,
            inc_flux,
            r_branch,
        } = mode;
        let (stokes, path_pdf) = (&mut *state.stokes, &mut *state.path_pdf);

        let mut dirs = [None; NUM_CHANNELS];
        let mut hero_match = [false; NUM_CHANNELS];
        for k in 0..NUM_CHANNELS {
            let n_ord_k = geo.n_o_ch[k];
            let Some((final_dir_k, n2k_dir)) = channel_entry_dir(ubctx, ray, use_extraordinary, k)
            else {
                stokes[k] = stokes[k].scale(0.0);
                path_pdf[k] = 0.0;
                continue;
            };
            dirs[k] = Some(final_dir_k);
            let hero = ctx.hero_idx;
            let n2_hero_dir = if use_extraordinary {
                geo.n2_ch[hero]
            } else {
                geo.n_o_ch[hero]
            };
            let direction_matches = direction_matches(
                exit.direction_match,
                final_dir_k,
                final_refr_dir,
                k == hero,
                [geo.n1, n2k_dir, n_ord_k],
                [geo.n1, n2_hero_dir, geo.n_o_ch[hero]],
                ExactExtra {
                    material: ctx.material,
                    lambdas: (ctx.lambdas[k], ctx.lambdas[hero]),
                    uniaxial_e: use_extraordinary,
                    biaxial: false,
                },
            );
            hero_match[k] = direction_matches;
            if !direction_matches {
                stokes[k] = stokes[k].scale(0.0);
                if exit.enabled {
                    // Technique k stays a live member of every compatible channel's MIS
                    // family -- keep its own entry-transmit density accumulating (the same
                    // `t_unpol_k` the matching case below folds in); only its radiance
                    // ends here. See `apply_refract_channel`'s scalar counterpart.
                    path_pdf[k] *= entry_transmit_unpol_density(&solves.channel_pair(ubctx, k));
                } else {
                    path_pdf[k] = 0.0;
                }
                continue;
            }

            let pair_k = solves.channel_pair(ubctx, k);
            let (sol_perp_k, sol_par_k) = pair_k;
            let (t_perp_row, t_par_row, flux_k, mode_dir) = if use_extraordinary {
                (
                    sol_perp_k.t_e,
                    sol_par_k.t_e,
                    sol_perp_k.flux_e,
                    sol_perp_k.e_hat,
                )
            } else {
                (
                    sol_perp_k.t_o,
                    sol_par_k.t_o,
                    sol_perp_k.flux_o,
                    sol_perp_k.o_hat,
                )
            };
            let p_mode_k =
                uniaxial_fresnel::mode_power(t_perp_row, t_par_row, flux_k, inc_flux, stokes[k]);
            let deposit_i = p_mode_k / p_mode_hero_frac;
            let (cos_2psi, sin_2psi) =
                uniaxial_fresnel::azimuth2_in_frame(mode_dir, frame.s_axis, p_axis_transmitted);
            stokes[k] =
                StokesVector::new(deposit_i, deposit_i * cos_2psi, deposit_i * sin_2psi, 0.0)
                    .scale(1.0 / (1.0 - r_branch));

            path_pdf[k] *= entry_transmit_unpol_density(&pair_k);
        }
        // The uniaxial entry is an interior dispersive event -- narrow every channel's MIS
        // family, see `narrow_compat`'s doc comment.
        if exit.enabled {
            narrow_compat(
                &mut exit.compat,
                &dirs,
                ctx.hero_idx,
                hero_match,
                exit.direction_match,
            );
        }
    }
}
