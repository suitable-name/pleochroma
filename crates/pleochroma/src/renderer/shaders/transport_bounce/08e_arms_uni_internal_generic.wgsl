// Arm 4: Uniaxial internal/exit bounce, both branches (the megakernel).
fn bounce_arm_uni_internal_core(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    bounce: u32,
    seed0: u32,
    observer: vec3<f32>,
) -> u32 {
    return bounce_arm_uni_internal_branches(s, h, rc, bounce, seed0, observer, true, true);
}

// The hero's (channel 0's) branch decision at an internal uniaxial event: reflect probability,
// exact ordinary-mode share, whether the path reflects, and for a transmit the refracted direction
// and exit split weight. `park` marks a transmit draw in a kernel that runs only the reflect branch.
struct UniInternalHero {
    park: bool,
    reflects: bool,
    r_branch: f32,
    p_o_exact: f32,
    r_div: f32,
    refr_dir: vec3<f32>,
}

// What the channel loop of the uniaxial internal arm leaves for the ray update.
struct UniInternalOutcome {
    park: bool,
    reflects: bool,
    p_o_exact: f32,
    hero_refr_dir: vec3<f32>,
}

// Bit k: channel k is not totally reflected at this angle (stages an exit leaf); zero if none.
fn uni_internal_producers(leaf_on: bool, cos_i: f32) -> u32 {
    var producers: u32 = 0u;
    if (leaf_on) {
        for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
            if (IDX_N_MEDIUM[k] * IDX_N_MEDIUM[k] * fma(-cos_i, cos_i, 1.0) <= 1.0) {
                producers = producers | (1u << k);
            }
        }
    }
    return producers;
}

// The hero's solve decides the branch: it draws reflect or transmit, and on a transmit sets
// the hero's refracted direction and the exit split weight.
fn uni_internal_hero(
    h: ptr<function, BounceHit>,
    idx: IndexSetup,
    sol: InternalSolW,
    bounce: u32,
    seed0: u32,
    run_reflect: bool,
    run_transmit: bool,
) -> UniInternalHero {
    var hero = UniInternalHero(false, false, 0.0, 0.0, 1.0, vec3<f32>(0.0, 0.0, 0.0));
    let normal = (*h).shading_normal;
    let wave_dir_at_bounce = (*h).wave_dir_at_bounce;
    let cos_i = idx.cos_i;
    let flux_inc_hero_i = max(sol.flux_inc, 1e-12);
    let ro_pow_hero = cplx_norm_sqr(sol.r_o) * sol.flux_ro;
    let re_pow_hero = cplx_norm_sqr(sol.r_e) * sol.flux_re;
    hero.r_branch = clamp((ro_pow_hero + re_pow_hero) / flux_inc_hero_i, R_UNPOL_SELECT_MIN, R_UNPOL_SELECT_MAX);
    hero.p_o_exact = ro_pow_hero / max(ro_pow_hero + re_pow_hero, 1e-12);
    let internal_rng_bounce = unit_from_u32(discrete_draw(seed0, bounce, FRESNEL_BRANCH_STREAM));
    hero.r_div = select(hero.r_branch, 1.0, collect_on);
    hero.reflects = run_reflect && (collect_on || internal_rng_bounce < hero.r_branch);
    if (hero.reflects) {
        return hero;
    }
    if (!run_transmit) {
        // The transmit branch runs in the other kernel; nothing is written yet.
        hero.park = true;
        return hero;
    }
    let eta_dir_i = idx.n1 / idx.n2;
    let sin2_t_dir_i = min(eta_dir_i * eta_dir_i * fma(-cos_i, cos_i, 1.0), 1.0);
    let cos_t_dir_i = sqrt(max(1.0 - sin2_t_dir_i, 0.0));
    hero.refr_dir = normalize(eta_dir_i * wave_dir_at_bounce + fma(eta_dir_i, cos_i, -cos_t_dir_i) * normal);
    // The volume shadow has no competing density for a crystal exit.
    return hero;
}

// A reflecting channel: it stages its exit leaf from the incident state when exit collection is
// on, then takes the reflection scaled by the hero's selection probability.
fn uni_internal_reflect_channel(
    h: ptr<function, BounceHit>,
    k: u32,
    sol: InternalSolW,
    cos_i: f32,
    n_inc_k: f32,
    internal_leaf_on: bool,
    internal_producers: u32,
    internal_r_div: f32,
) {
    let normal = (*h).shading_normal;
    let wave_dir_at_bounce = (*h).wave_dir_at_bounce;
    if (internal_leaf_on && (internal_producers & (1u << k)) != 0u) {
        // Leaf from the incident state, as `uniaxial_exit_leaf_intensities` does on the
        // CPU.
        let n_inc_leaf = IDX_N_MEDIUM[k];
        let cos_t_leaf = sqrt(max(1.0 - n_inc_leaf * n_inc_leaf * fma(-cos_i, cos_i, 1.0), 0.0));
        let et_leaf = compute_uniaxial_exit_transmission(sol, 0.0, RAY_STOKES[k].x);
        collect_stage_leaf(
            h, k,
            normalize(n_inc_leaf * wave_dir_at_bounce + fma(n_inc_leaf, cos_i, -cos_t_leaf) * normal),
            et_leaf.transmitted.x,
            collect_leaf_weight(RAY_COMPAT[k], internal_producers),
        );
    }
    let flux_inc_k = max(sol.flux_inc, 1e-12);
    // `fma` matches `apply_uniaxial_internal_reflect_channels` bit for bit. Without it
    // the result differs by 1 ULP.
    let r_total_k = min(fma(cplx_norm_sqr(sol.r_e), sol.flux_re, cplx_norm_sqr(sol.r_o) * sol.flux_ro) / flux_inc_k, 1.0);
    RAY_STOKES[k] = RAY_STOKES[k] * (r_total_k / internal_r_div);
    // A channel past its own critical angle reflects all of its energy with no branch
    // choice: its density is left as it is (`apply_uniaxial_internal_reflect_solved`).
    let sin2_t_reflect = n_inc_k * n_inc_k * fma(-cos_i, cos_i, 1.0);
    if (!collect_on && sin2_t_reflect <= 1.0) {
        RAY_PATH_PDF[k] = RAY_PATH_PDF[k] * clamp(r_total_k, 1e-4, 1.0 - 1e-4);
    }
}

// The channel loop of the uniaxial internal arm. One loop runs the reflect or the transmit
// branch, so the solver has one call site. Channel 0's solve is the hero's (inside the stone
// `n1 == IDX_N_MEDIUM[0]`, `n_o_hero == HOIST_N_O[0]`, and the hero solves with
// `IDX_N_E_RAW[0]`), so the first iteration draws the branch from it before it runs channel 0.
fn uni_internal_channels(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    idx: IndexSetup,
    bounce: u32,
    seed0: u32,
    run_reflect: bool,
    run_transmit: bool,
    internal_leaf_on: bool,
    internal_producers: u32,
) -> UniInternalOutcome {
    let hit_point = (*h).hit_point;
    let normal = (*h).shading_normal;
    let wave_dir_at_bounce = (*h).wave_dir_at_bounce;
    let c_axis = rc.c_axis;
    let cos_i = idx.cos_i;
    let uframe = idx.uframe;
    let n1 = idx.n1;
    var internal_r_branch: f32 = 0.0;
    var internal_p_o_exact: f32 = 0.0;
    var internal_r_div: f32 = 1.0;
    var internal_reflects = false;
    var hero_refr_dir_i = vec3<f32>(0.0, 0.0, 0.0);
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        // Captured before the mutations below, so the split branch still has the original
        // incident value.
        let original_stokes_i = RAY_STOKES[k].x;
        let n_inc_k = IDX_N_MEDIUM[k];
        // The transmit branch tests a channel's own critical angle before it solves
        // (`apply_uniaxial_internal_transmit_channels`); the hero (channel 0) solves first for
        // the branch draw.
        if (k != 0u && !internal_reflects && n_inc_k * n_inc_k * fma(-cos_i, cos_i, 1.0) > 1.0) {
            RAY_STOKES[k] = RAY_STOKES[k] * 0.0;
            RAY_PATH_PDF[k] = 0.0;
            continue;
        }
        let sol = internal_solve(n_inc_k, HOIST_N_O[k], IDX_N_E_RAW[k], c_axis, uframe, !(*s).is_extraordinary);
        if (k == 0u) {
            let hero = uni_internal_hero(h, idx, sol, bounce, seed0, run_reflect, run_transmit);
            if (hero.park) {
                return UniInternalOutcome(true, false, 0.0, vec3<f32>(0.0, 0.0, 0.0));
            }
            internal_r_branch = hero.r_branch;
            internal_p_o_exact = hero.p_o_exact;
            internal_r_div = hero.r_div;
            internal_reflects = hero.reflects;
            hero_refr_dir_i = hero.refr_dir;
        }
        if (internal_reflects) {
            uni_internal_reflect_channel(h, k, sol, cos_i, n_inc_k, internal_leaf_on, internal_producers, internal_r_div);
            continue;
        }
        // Uniaxial exact exit (crystal to air). A mismatched channel resolves its own split and
        // keeps `path_pdf` accumulating through this event's exit factor. It never narrows
        // `compat`. See `apply_uniaxial_internal_transmit_channels` on the CPU.
        let eta_dir_k = n_inc_k;
        let sin2_t_k = eta_dir_k * eta_dir_k * fma(-cos_i, cos_i, 1.0);
        if (sin2_t_k > 1.0) {
            RAY_STOKES[k] = RAY_STOKES[k] * 0.0;
            RAY_PATH_PDF[k] = 0.0;
            continue;
        }
        let cos_t_k = sqrt(max(1.0 - sin2_t_k, 0.0));
        let refr_wave_dir_k = normalize(eta_dir_k * wave_dir_at_bounce + fma(eta_dir_k, cos_i, -cos_t_k) * normal);
        let direction_matches_i = directions_match(refr_wave_dir_k, hero_refr_dir_i);
        if (!direction_matches_i) {
            // Chromatic termination.
            let prefix_path_pdf_k = RAY_PATH_PDF[k];
            RAY_STOKES[k] = RAY_STOKES[k] * 0.0;
            RAY_PATH_PDF[k] = 0.0;
            let et_mm = compute_uniaxial_exit_transmission(sol, internal_r_branch, original_stokes_i);
            let t_unpol_k_mm = clamp(et_mm.i_unit, 1e-4, 1.0 - 1e-4);
            RAY_PATH_PDF[k] = prefix_path_pdf_k * t_unpol_k_mm;
            if (original_stokes_i > 0.0) {
                (*h).split_mask = (*h).split_mask | (1u << k);
                HIT_SPLIT_DIR[k] = vec4<f32>(refr_wave_dir_k, et_mm.transmitted.x);
                // A crystal exit has no competing light density: weight 1.
                (*h).split_mis_weight = 1.0;
            }
            continue;
        }

        // Matching direction: plain transmission.
        let et = compute_uniaxial_exit_transmission(sol, internal_r_branch, original_stokes_i);
        RAY_STOKES[k] = et.transmitted;
        let t_unpol_k = clamp(et.i_unit, 1e-4, 1.0 - 1e-4);
        RAY_PATH_PDF[k] = RAY_PATH_PDF[k] * t_unpol_k;
    }
    return UniInternalOutcome(false, internal_reflects, internal_p_o_exact, hero_refr_dir_i);
}

// The ray after the channel loop: the reflected ray (with the mode-coupling relabel) or the
// refracted exit ray.
fn uni_internal_finish(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    idx: IndexSetup,
    bounce: u32,
    seed0: u32,
    outcome: UniInternalOutcome,
) {
    let hit_point = (*h).hit_point;
    let normal = (*h).shading_normal;
    let wave_dir_at_bounce = (*h).wave_dir_at_bounce;
    let c_axis = rc.c_axis;
    let is_biaxial = rc.is_biaxial;
    let current_plane_normal = (*s).prev_plane_normal;
    if (outcome.reflects) {
        let new_k_i = wave_dir_at_bounce - 2.0 * dot(wave_dir_at_bounce, normal) * normal;
        (*s).k = new_k_i;
        (*s).is_extraordinary = internal_mode_coupling_draw(
            c_axis, is_biaxial, current_plane_normal, new_k_i,
            RAY_STOKES[0].x, RAY_STOKES[0].y, RAY_STOKES[0].z, true, outcome.p_o_exact, seed0, bounce,
        );
        // The energy direction `S'` of the reflected wave: `poynting_dir_for_mode` for `k'` and
        // the mode label the coupling draw just left (`dispatch_bounce` takes it after
        // `maybe_apply_internal_mode_coupling`).
        let s_prime_i = poynting_dir_for_mode(
            rc.is_anisotropic, is_biaxial, (*s).inside_gem, (*s).is_extraordinary, new_k_i, c_axis,
            idx.n_o_hero, idx.n_e_hero, rc.n_alpha_hero, rc.n_beta_hero, rc.n_gamma_hero,
            rc.biax_ax0, rc.biax_ax1, rc.biax_ax2,
        );
        (*s).origin = hit_point + s_prime_i * RAY_EPS;
        (*s).dir = s_prime_i;
    } else {
        (*s).origin = hit_point + outcome.hero_refr_dir * RAY_EPS;
        (*s).dir = outcome.hero_refr_dir;
        (*s).k = outcome.hero_refr_dir;
        (*s).inside_gem = false;
    }
}

// The uniaxial internal arm with only the branches the caller runs. The event wavefront runs the
// reflect and the transmit branch as two kernels, because the Adreno 740 driver does not link the
// whole arm. With `run_reflect` alone, a ray that draws the transmit branch returns `PHASE_PARK`
// before anything is written, so the other kernel starts from the same ray; with `run_transmit`
// alone the arm takes the transmit branch without the draw. Constant arguments leave one branch
// in each kernel.
fn bounce_arm_uni_internal_branches(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    bounce: u32,
    seed0: u32,
    observer: vec3<f32>,
    run_reflect: bool,
    run_transmit: bool,
) -> u32 {
    let idx = bounce_arm_index(s, h, rc);
    // ---- INTERNAL: mirrors apply_uniaxial_internal_bounce ----
    // Exit collection: no draw. Each channel that can transmit stages its exit leaf (its
    // transmitted intensity along its refracted direction, undivided). The path takes the
    // reflection undivided too: `internal_r_div` is 1 under collection. `internal_producers`
    // masks the channels not totally reflected here. A leaf from the last iteration earns
    // nothing (`ExitCollect::credit`).
    let internal_leaf_on = run_reflect && collect_on && bounce + 1u < params.max_bounces;
    let internal_producers = uni_internal_producers(internal_leaf_on, idx.cos_i);
    let outcome = uni_internal_channels(
        s, h, rc, idx, bounce, seed0, run_reflect, run_transmit, internal_leaf_on, internal_producers,
    );
    if (outcome.park) {
        return PHASE_PARK;
    }
    uni_internal_finish(s, h, rc, idx, bounce, seed0, outcome);
    return PHASE_NEXT;
}

// The mode of an entry into an anisotropic material, chosen before the reflect-or-transmit draw.
// `entry_valid` is nonzero when the polarization-weighted selection applies, and then
// `cos_2psi_x` and `sin_2psi_x` are the chosen mode's doubled polarization azimuth.
struct GenericEntryMode {
    entering_anisotropic: bool,
    use_extraordinary: bool,
    entry_valid: u32,
    cos_2psi_x: f32,
    sin_2psi_x: f32,
}

// On an air-to-crystal entry into an anisotropic material the eigenmode (ordinary, mode A,
// or extraordinary, mode B) is chosen here, before the reflect-or-transmit draw, and both
// branches share the choice. First, the choice is polarization-weighted
// (`entry_eigenmode_selection`), so a beam aligned with the ordinary axis also reflects
// more readily at the ordinary index. Second, the reflect Fresnel coefficients use the same
// mode's index as the transmit branch, so `R + T == 1` for the selected mode. See
// `apply_partial_fresnel_bounce` on the CPU. A biaxial material has no uniaxial ordinary
// mode, so both steps are gated on `!is_biaxial`.
fn generic_entry_mode(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    bounce: u32,
    seed0: u32,
) -> GenericEntryMode {
    let entering_anisotropic = !(*s).inside_gem && rc.is_anisotropic;
    var entry_valid = 0u;
    var entry_cos_2psi_o = 0.0;
    var entry_sin_2psi_o = 0.0;
    var p_o = 0.5;
    if (entering_anisotropic && !rc.is_biaxial) {
        let sel = entry_eigenmode_selection(
            rc.c_axis, (*s).prev_plane_normal, (*h).wave_dir_at_bounce,
            RAY_STOKES[0].x, RAY_STOKES[0].y, RAY_STOKES[0].z,
        );
        entry_valid = sel.valid;
        entry_cos_2psi_o = sel.cos_2psi_o;
        entry_sin_2psi_o = sel.sin_2psi_o;
        if (sel.valid != 0u) {
            p_o = sel.p_o;
        }
    }
    var use_extraordinary = (*s).is_extraordinary;
    if (entering_anisotropic) {
        // The draw is read only in the comparison below, so it runs only on an anisotropic entry.
        let mode_split_rand = unit_from_u32(discrete_draw(seed0, bounce, BIREFRINGENT_SPLIT_STREAM));
        // Must match the CPU's `mode_split_rand < (1.0 - p_o)` exactly, same operator and sense.
        // `rand >= p_o` has the same probability but picks the other half of the draw, which
        // assigns the opposite mode. Do not simplify.
        use_extraordinary = mode_split_rand < (1.0 - p_o);
    }
    // The chosen mode's own doubled polarization azimuth, for the per-channel
    // eigenmode projection in the REFRACT arm below -- meaningless unless
    // `entry_valid != 0u`. Extraordinary is perpendicular to ordinary
    // (psi_e == psi_o + 90deg), so its doubled azimuth is the negation of the
    // ordinary one.
    var entry_cos_2psi_x = entry_cos_2psi_o;
    var entry_sin_2psi_x = entry_sin_2psi_o;
    if (use_extraordinary) {
        entry_cos_2psi_x = -entry_cos_2psi_o;
        entry_sin_2psi_x = -entry_sin_2psi_o;
    }
    return GenericEntryMode(entering_anisotropic, use_extraordinary, entry_valid, entry_cos_2psi_x, entry_sin_2psi_x);
}

// Bit k is set for each channel that is not totally reflected at this angle (it stages an exit
// leaf). All bits are set when no per-channel leaf is staged (`leaf_inside` false).
fn generic_producers(leaf_inside: bool, cos_i: f32) -> u32 {
    var producers: u32 = 0xFFu;
    if (leaf_inside) {
        producers = 0u;
        for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
            if (IDX_N_MEDIUM[k] * IDX_N_MEDIUM[k] * fma(-cos_i, cos_i, 1.0) <= 1.0) {
                producers = producers | (1u << k);
            }
        }
    }
    return producers;
}

// REFLECT of the generic arm: each channel applies its own Fresnel or TIR matrix, divided by the
// hero's selection probability `r_unpol`. At an entry under exit collection it only stages the
// mirror leaf of each channel (`collect_entry`).
fn generic_reflect_branch(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    idx: IndexSetup,
    bounce: u32,
    seed0: u32,
    r_div: f32,
    collect_entry: bool,
) {
    let hit_point = (*h).hit_point;
    let normal = (*h).shading_normal;
    let wave_dir_at_bounce = (*h).wave_dir_at_bounce;
    let c_axis = rc.c_axis;
    let is_anisotropic = rc.is_anisotropic;
    let is_biaxial = rc.is_biaxial;
    let cos_i = idx.cos_i;
    let sin_i = idx.sin_i;
    // Exit collection: no draw. Inside the gem, each transmitting channel stages its exit leaf
    // and the path takes the reflection undivided (`r_div` is 1). At an entry the reflect loop
    // only stages the mirror leaf of each channel, scaled by the surface glare at bounce 0. A
    // leaf from the last iteration earns nothing (`ExitCollect::credit`).
    let generic_leaf_on = collect_on && bounce + 1u < params.max_bounces;
    let producers = generic_producers(generic_leaf_on && (*s).inside_gem, cos_i);
    let generic_leaf_scale = collect_surface_leaf_scale(bounce);
    let generic_mirror_dir = wave_dir_at_bounce - 2.0 * dot(wave_dir_at_bounce, normal) * normal;
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        let n1k = select(1.0, IDX_N_MEDIUM[k], (*s).inside_gem);
        let n2k = select(IDX_N_MEDIUM[k], 1.0, (*s).inside_gem);
        let etak = n1k / n2k;
        let sin2_t_k = etak * etak * fma(-cos_i, cos_i, 1.0);
        var refl = mat4x4<f32>();
        if (sin2_t_k > 1.0) {
            let delta_k = tir_phase_delta(n1k, cos_i, sin_i);
            refl = mueller_tir_retardation(delta_k);
        } else {
            let cos_t_k = sqrt(max(1.0 - sin2_t_k, 0.0));
            let r_s_k = fma(n2k, -cos_t_k, n1k * cos_i) / fma(n2k, cos_t_k, n1k * cos_i);
            let r_p_k = fma(n1k, -cos_t_k, n2k * cos_i) / fma(n1k, cos_t_k, n2k * cos_i);
            let r_unpol_k = clamp(0.5 * fma(r_p_k, r_p_k, r_s_k * r_s_k), R_UNPOL_MIN, R_UNPOL_MAX);
            if (!collect_on) {
                RAY_PATH_PDF[k] = RAY_PATH_PDF[k] * r_unpol_k;
            }
            refl = mueller_fresnel_reflection(r_s_k, r_p_k);
            if (generic_leaf_on && (*s).inside_gem) {
                // `scalar_exit_leaf_intensities` and `exit_leaf_dirs`, from the incident state.
                let ct_leaf = compute_channel_transmission(
                    n1k, n2k, cos_i, cos_t_k, 0.0, false, false, 0.0, 0.0, RAY_STOKES[k],
                );
                collect_stage_leaf(
                    h, k,
                    normalize(etak * wave_dir_at_bounce + fma(etak, cos_i, -cos_t_k) * normal),
                    ct_leaf.transmitted.x,
                    collect_leaf_weight(RAY_COMPAT[k], producers),
                );
            }
        }
        let reflected_k = refl * RAY_STOKES[k];
        if (collect_entry) {
            // The mirror leaf of an entry; the incident state goes on to the refract loop.
            if (generic_leaf_on) {
                collect_stage_leaf(
                    h, k, generic_mirror_dir, reflected_k.x,
                    collect_leaf_weight(RAY_COMPAT[k], 0xFFu) * generic_leaf_scale,
                );
            }
        } else {
            RAY_STOKES[k] = reflected_k * (1.0 / r_div);
        }
    }
    // Reflects the wave normal `k`.
    let k_prime = wave_dir_at_bounce - 2.0 * dot(wave_dir_at_bounce, normal) * normal;
    (*s).k = k_prime;
    // This arm never changes `(*inside_gem)` (unlike the refract arm
    // below, which always flips it), so `(*inside_gem)` here still holds its
    // pre-bounce value -- an internal reflection iff it was already true.
    if (is_anisotropic && (*s).inside_gem) {
        // No stokes or path_pdf scaling: a relabeling, not a split. This arm handles biaxial
        // and degenerate-axis uniaxial materials, where no exact p_o exists, so the
        // polarization heuristic runs.
        (*s).is_extraordinary = internal_mode_coupling_draw(
            c_axis, is_biaxial, (*s).prev_plane_normal, k_prime,
            RAY_STOKES[0].x, RAY_STOKES[0].y, RAY_STOKES[0].z, false, 0.0, seed0, bounce,
        );
    }
    // The energy direction `S'` of the reflected wave: `poynting_dir_for_mode` for `k'` and
    // the mode label the coupling draw above left (`dispatch_bounce` takes it after
    // `maybe_apply_internal_mode_coupling`); outside the crystal it is `k'`.
    let s_prime = poynting_dir_for_mode(
        is_anisotropic, is_biaxial, (*s).inside_gem, (*s).is_extraordinary, k_prime, c_axis,
        idx.n_o_hero, idx.n_e_hero, rc.n_alpha_hero, rc.n_beta_hero, rc.n_gamma_hero,
        rc.biax_ax0, rc.biax_ax1, rc.biax_ax2,
    );
    (*s).origin = hit_point + s_prime * RAY_EPS;
    (*s).dir = s_prime;
}

// The hero's refracted wave normal `new_k` and energy direction `final_refr_dir` of the generic
// refract branch.
struct GenericRefractHero {
    new_k: vec3<f32>,
    final_refr_dir: vec3<f32>,
}

// Hero direction, computed before the channel loop so each channel's own direction can be
// compared with it. The ordinary ray of a uniaxial material is not walked off. The
// extraordinary Poynting direction is displaced by the walk-off angle. For a biaxial entry both
// modes walk off via `biaxial_mode_poynting_dir`, using `n_biax_a_hero` and `n_biax_b_hero`.
// `refr_wave_dir` is the Snell-refracted wave normal `k'`, from `wave_dir_at_bounce` and not S.
// It goes into `new_k` alongside the Poynting direction `final_refr_dir` (`S'`), since both are
// needed later.
fn generic_refract_hero(
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    idx: IndexSetup,
    mode: GenericEntryMode,
) -> GenericRefractHero {
    let normal = (*h).shading_normal;
    let wave_dir_at_bounce = (*h).wave_dir_at_bounce;
    let cos_i = idx.cos_i;
    let n1 = idx.n1;
    let n_o_hero = idx.n_o_hero;
    var new_k = vec3<f32>(0.0, 0.0, 0.0);
    var final_refr_dir = vec3<f32>(0.0, 0.0, 0.0);
    if (mode.entering_anisotropic && rc.is_biaxial) {
        let n2_hero_dir = select(idx.n_biax_a_hero, idx.n_biax_b_hero, mode.use_extraordinary);
        let eta_dir = n1 / n2_hero_dir;
        let sin2_t_dir = min(eta_dir * eta_dir * fma(-cos_i, cos_i, 1.0), 1.0);
        let cos_t_dir = sqrt(max(1.0 - sin2_t_dir, 0.0));
        let refr_wave_dir = normalize(
            eta_dir * wave_dir_at_bounce + fma(eta_dir, cos_i, -cos_t_dir) * normal,
        );
        new_k = refr_wave_dir;
        final_refr_dir = biaxial_mode_poynting_dir(rc.n_alpha_hero, rc.n_beta_hero, rc.n_gamma_hero, rc.biax_ax0, rc.biax_ax1, rc.biax_ax2, refr_wave_dir, mode.use_extraordinary);
    } else {
        let n2_hero_dir = select(idx.n2, n_o_hero, mode.entering_anisotropic && !mode.use_extraordinary);
        let eta_dir = n1 / n2_hero_dir;
        let sin2_t_dir = min(eta_dir * eta_dir * fma(-cos_i, cos_i, 1.0), 1.0);
        let cos_t_dir = sqrt(max(1.0 - sin2_t_dir, 0.0));
        let refr_wave_dir = normalize(
            eta_dir * wave_dir_at_bounce + fma(eta_dir, cos_i, -cos_t_dir) * normal,
        );
        new_k = refr_wave_dir;
        final_refr_dir = refr_wave_dir;
        if (mode.entering_anisotropic && mode.use_extraordinary) {
            final_refr_dir = extraordinary_poynting_dir(refr_wave_dir, rc.c_axis, n_o_hero, idx.n_e_hero);
        }
    }
    return GenericRefractHero(new_k, final_refr_dir);
}

// The energy direction of channel `k`'s refracted wave. Compared against the stored hero
// direction, not a recomputed one. Biaxial: channel k walks off with its own `IDX_N_ALPHA`,
// `IDX_N_BETA` and `IDX_N_GAMMA`, at its own refracted wave direction. Uniaxial extraordinary:
// `extraordinary_poynting_dir`, with the channel's true n_e(lambda) (`bounce_index_setup`'s
// `IDX_N_E_RAW`: the extraordinary curve when the material carries one, else
// `n_o + birefringence_delta`, the identical f32 sum).
fn generic_channel_dir(
    k: u32,
    refr_wave_dir_k: vec3<f32>,
    rc: RayConstants,
    mode: GenericEntryMode,
) -> vec3<f32> {
    var final_dir_k = refr_wave_dir_k;
    if (mode.entering_anisotropic && rc.is_biaxial) {
        final_dir_k = biaxial_mode_poynting_dir(IDX_N_ALPHA[k], IDX_N_BETA[k], IDX_N_GAMMA[k], rc.biax_ax0, rc.biax_ax1, rc.biax_ax2, refr_wave_dir_k, mode.use_extraordinary);
    } else if (mode.entering_anisotropic && mode.use_extraordinary) {
        let n_e_k = IDX_N_E_RAW[k];
        final_dir_k = extraordinary_poynting_dir(refr_wave_dir_k, rc.c_axis, HOIST_N_O[k], n_e_k);
    }
    return final_dir_k;
}

// A refracted channel whose direction matches the hero's: the Fresnel transmission applies to
// its Stokes state.
fn generic_refract_matched(
    k: u32,
    n1k: f32,
    n2k: f32,
    cos_i: f32,
    cos_t_k: f32,
    mode: GenericEntryMode,
    r_t: f32,
) {
    let t_s_k = (2.0 * n1k * cos_i) / fma(n2k, cos_t_k, n1k * cos_i);
    let t_p_k = (2.0 * n1k * cos_i) / fma(n1k, cos_t_k, n2k * cos_i);
    let trans = mueller_fresnel_transmission(n1k, n2k, cos_i, cos_t_k, t_s_k, t_p_k);
    // Project the channel's incident Stokes onto the selected eigenmode before
    // transmission (see `entry_eigenmode_selection`). The result is fully linear
    // along the mode axis (`w` and `V` zeroed), at the channel's unscaled intensity.
    // `entry_valid == 0u` (biaxial, or negligible linear polarization) skips the
    // projection.
    var incident_k = RAY_STOKES[k];
    if (mode.entering_anisotropic && mode.entry_valid != 0u) {
        let i_k = RAY_STOKES[k].x;
        incident_k = vec4<f32>(i_k, i_k * mode.cos_2psi_x, i_k * mode.sin_2psi_x, 0.0);
    }
    // No division by the selection probability (see above).
    RAY_STOKES[k] = (trans * incident_k) * (1.0 / (1.0 - r_t));
    let r_s_k = fma(n2k, -cos_t_k, n1k * cos_i) / fma(n2k, cos_t_k, n1k * cos_i);
    let r_p_k = fma(n1k, -cos_t_k, n2k * cos_i) / fma(n1k, cos_t_k, n2k * cos_i);
    let r_unpol_k = clamp(0.5 * fma(r_p_k, r_p_k, r_s_k * r_s_k), R_UNPOL_MIN, R_UNPOL_MAX);
    // No extra factor: a uniform per-channel factor cancels in the MIS weight. See
    // refraction.rs.
    if (!collect_on) {
        RAY_PATH_PDF[k] = RAY_PATH_PDF[k] * (1.0 - r_unpol_k);
    }
}

// The channel loop of the generic refract branch. On an air-to-crystal entry the selected
// mode's Fresnel transmittance applies to its projected Stokes state at unscaled intensity.
// The selection probability equals that mode's energy fraction, so the multiply and the divide
// cancel. Interior mismatches only narrow `compat` and never split; an exit mismatch stages
// its split. `final_refr_dir` is the hero's energy direction, `is_exit_event` is `inside_gem`
// before the flip, and `split_mis_weight` is the exit split's weight.
fn generic_refract_channels(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    idx: IndexSetup,
    mode: GenericEntryMode,
    final_refr_dir: vec3<f32>,
    is_exit_event: bool,
    split_mis_weight: f32,
    r_unpol: f32,
    r_t: f32,
) {
    let hit_point = (*h).hit_point;
    let normal = (*h).shading_normal;
    let wave_dir_at_bounce = (*h).wave_dir_at_bounce;
    let is_biaxial = rc.is_biaxial;
    let cos_i = idx.cos_i;
    let n_o_hero = idx.n_o_hero;
    let n_e_hero = idx.n_e_hero;
    let n_biax_a_hero = idx.n_biax_a_hero;
    let n1 = idx.n1;
    let n2 = idx.n2;
    let entering_anisotropic = mode.entering_anisotropic;
    let use_extraordinary = mode.use_extraordinary;
    // Bit k: channel k refracted (`EXIT_DIRS[k]` holds its direction); that direction
    // matches the hero's. `narrow_compat` reads only the slots whose bit is set.
    var scalar_dirs_valid: u32 = 0u;
    var scalar_hero_match: u32 = 0u;
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        // captured before any mutation below, so the mismatch/split
        // branch (which needs the ORIGINAL incident value after `RAY_STOKES[k]`
        // has already been zeroed by the unchanged chromatic-termination
        // bookkeeping) can still compute k's own transmission.
        let original_stokes_k = RAY_STOKES[k];
        let n1k = select(1.0, IDX_N_MEDIUM[k], (*s).inside_gem);
        var n2k = select(IDX_N_MEDIUM[k], 1.0, (*s).inside_gem);
        if (entering_anisotropic && !use_extraordinary) {
            if (is_biaxial) {
                n2k = IDX_N_BIAX_A[k];
            } else {
                n2k = HOIST_N_O[k];
            }
        }
        let ratio_k = n1k / n2k;
        let sin2_t_k = (ratio_k * ratio_k) * fma(-cos_i, cos_i, 1.0);
        if (sin2_t_k > 1.0) {
            // Chromatic termination: channel k cannot transmit at this angle, though the
            // hero can. Its Stokes and `path_pdf` go to exactly 0, not just down-weighted.
            RAY_STOKES[k] = RAY_STOKES[k] * 0.0;
            RAY_PATH_PDF[k] = 0.0;
            continue;
        }
        let cos_t_k = sqrt(max(1.0 - sin2_t_k, 0.0));
        let refr_wave_dir_k = normalize(
            ratio_k * wave_dir_at_bounce + fma(ratio_k, cos_i, -cos_t_k) * normal,
        );
        let final_dir_k = generic_channel_dir(k, refr_wave_dir_k, rc, mode);
        EXIT_DIRS[k] = final_dir_k;
        scalar_dirs_valid = scalar_dirs_valid | (1u << k);
        let direction_matches = directions_match(final_dir_k, final_refr_dir);
        scalar_hero_match = scalar_hero_match | (u32(direction_matches) << k);
        if (direction_matches) {
            generic_refract_matched(k, n1k, n2k, cos_i, cos_t_k, mode, r_t);
        } else {
            // Chromatic termination. The Stokes contribution is lost either way, while
            // `path_pdf` keeps accumulating this event's transmit factor. At an exit event
            // the channel also stages its transmitted radiance along its refracted direction
            // for `try_split_exit_channel`. See the `else` branch of `apply_refract_channel`.
            let prefix_path_pdf_k = RAY_PATH_PDF[k];
            RAY_STOKES[k] = RAY_STOKES[k] * 0.0;
            RAY_PATH_PDF[k] = 0.0;
            let azimuth_valid_here = entering_anisotropic && mode.entry_valid != 0u;
            let ct = compute_channel_transmission(
                n1k, n2k, cos_i, cos_t_k, r_unpol, entering_anisotropic,
                azimuth_valid_here, mode.cos_2psi_x, mode.sin_2psi_x, original_stokes_k,
            );
            RAY_PATH_PDF[k] = prefix_path_pdf_k * (1.0 - ct.r_unpol_k);
            if (collect_on) {
                // No branch factor under exit collection (`restore_densities`).
                RAY_PATH_PDF[k] = prefix_path_pdf_k;
            }
            if (is_exit_event && original_stokes_k.x > 0.0) {
                (*h).split_mask = (*h).split_mask | (1u << k);
                HIT_SPLIT_DIR[k] = vec4<f32>(refr_wave_dir_k, ct.transmitted.x);
                (*h).split_mis_weight = split_mis_weight;
            }
        }
    }
    // An interior dispersive event (entry) narrows every channel's MIS family. An exit never
    // does. See `narrow_compat` in `transport_physics.wgsl`.
    if (!(*s).inside_gem) {
        narrow_compat(scalar_dirs_valid, scalar_hero_match);
    }
}

// REFRACT of the generic arm, as `optics::raytracer::apply_refract_bounce`: the drawn branch, or
// the undivided continuation of a collected entry (the reflect block then only staged the mirror
// leaf; the ray it wrote is overwritten here). `mode` is resolved by the caller, with no new
// draw.
fn generic_refract_branch(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    idx: IndexSetup,
    mode: GenericEntryMode,
    r_unpol: f32,
    r_t: f32,
) {
    let hero = generic_refract_hero(h, rc, idx, mode);
    // `is_exit_event` is `inside_gem` before the flip. Since `entering_anisotropic` requires
    // `!inside_gem`, this matches `apply_refract_channel`'s exit test.
    let is_exit_event = (*s).inside_gem;
    var split_mis_weight = 1.0;
    if (is_exit_event && (*h).phase_pdf_this_check < 0.0) {
        let light_pdf = nee_light_pdf((*h).phase_dir_this_check, rc.studio_key_dir);
        split_mis_weight = balance_heuristic(-(*h).phase_pdf_this_check, light_pdf);
    }
    generic_refract_channels(s, h, rc, idx, mode, hero.final_refr_dir, is_exit_event, split_mis_weight, r_unpol, r_t);
    (*s).origin = (*h).hit_point + hero.final_refr_dir * RAY_EPS;
    (*s).dir = hero.final_refr_dir;
    (*s).k = hero.new_k;
    // Only the scatter carry follows a transmission chain, on exits and re-entries.
    if ((*h).phase_pdf_this_check < 0.0) {
        (*s).pending_light_mis = (*h).phase_pdf_this_check;
        (*s).pending_light_mis_dir = (*h).phase_dir_this_check;
    }
    (*s).inside_gem = !(*s).inside_gem;
    if (mode.entering_anisotropic) {
        (*s).is_extraordinary = mode.use_extraordinary;
    }
}

