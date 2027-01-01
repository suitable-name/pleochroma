// Arm 1: Frosted finish bounce.
fn bounce_arm_frosted(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    bounce: u32,
    seed0: u32,
    observer: vec3<f32>,
) -> u32 {
    let idx = bounce_arm_index(s, h, rc);
    let hit_point = (*h).hit_point;
    let normal = (*h).shading_normal;
    let pre_bounce_inside_gem = (*h).pre_bounce_inside_gem;
    let is_anisotropic = rc.is_anisotropic;
    let is_biaxial = rc.is_biaxial;
    let c_axis = rc.c_axis;
    let studio_key_dir = rc.studio_key_dir;
    let current_plane_normal = (*s).prev_plane_normal;

    // optics::raytracer::surface::apply_ground_bounce (via dispatch_bounce): a GGX rough
    // dielectric. It replaces the TIR, partial-reflect and refract dispatch for frosted facets.
    // One micro-normal is drawn
    // from the visible-normal distribution of the facet's lobe; the exact mirror/Snell law at
    // it gives the direction, and the throughput is the Fresnel and masking ratio divided by
    // the tabulated directional albedo (`ground_albedo`), so a lossless rough interface keeps
    // its energy. The lobe is re-derived from `(*h).finish` (see `08c_surface.wgsl`).
    let gp = surface_ground_params((*h).finish, normal, pre_bounce_inside_gem, seed0, bounce);
    var ground = ground_ctx_new(
        normal, (*h).wave_dir_at_bounce, gp.lobe, gp.across, gp.has_across,
        idx.n1, idx.n2, idx.cos_i, idx.sin2_t,
    );
    ground.compensation = 1.0 / ground_albedo(ggx_alpha_mean(ground.lobe), ground.i.z, ground.n2 / ground.n1);
    let gs = ground_sample(
        ground,
        surface_unit_draw(seed0, bounce, FROSTED_DIR_U_STREAM),
        surface_unit_draw(seed0, bounce, FROSTED_DIR_V_STREAM),
        surface_unit_draw(seed0, bounce, FRESNEL_BRANCH_STREAM),
    );
    // NEE is eligible exactly for the outcomes that end outside the gem: a reflection while
    // outside, a transmission while inside. It runs before the throughput is scaled, like the
    // CPU's `apply_ground_bounce`.
    let exterior = gs.reflect_branch != pre_bounce_inside_gem;
    if (exterior && nee_light_available()) {
        nee_contribution_ground(
            ground, gs.reflect_branch, hit_point, seed0, bounce, studio_key_dir,
        );
        if (gs.valid) {
            // The density of the BSDF-sampled continuation given its branch, for the MIS weight
            // of its escape (the CPU's `pending_light_mis`).
            (*s).pending_light_mis = gs.pdf;
            (*s).pending_light_mis_dir = gs.dir;
        }
    }
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        // Depolarizing: the micro-scattering scrambles the phase. `path_pdf` takes the
        // probability of the branch drawn; the branch's energy fraction cancels against its
        // selection probability inside `gs.weight`.
        RAY_STOKES[k] = vec4<f32>(max(RAY_STOKES[k].x, 0.0) * gs.weight, 0.0, 0.0, 0.0);
        RAY_PATH_PDF[k] = RAY_PATH_PDF[k] * gs.branch_prob;
    }
    let new_dir = gs.dir;
    let new_inside_gem = pre_bounce_inside_gem != gs.crossed;
    var has_extraordinary_update = false;
    var extraordinary_update = false;
    if (gs.crossed && !pre_bounce_inside_gem && is_anisotropic) {
        // Mode SELECTION is a stochastic 50/50 draw with no throughput weighting, as for the
        // polished entry.
        has_extraordinary_update = true;
        extraordinary_update = surface_unit_draw(seed0, bounce, BIREFRINGENT_SPLIT_STREAM) < 0.5;
    }
    (*s).origin = hit_point + new_dir * RAY_EPS;
    (*s).dir = new_dir;
    // A frosted bounce depolarizes, so k collapses to S, as in `dispatch_bounce` for
    // `FacetFinish::Frosted`.
    (*s).k = new_dir;
    (*s).inside_gem = new_inside_gem;
    if (has_extraordinary_update) {
        (*s).is_extraordinary = extraordinary_update;
    }
    // Same `was_internal_reflection` as `dispatch_bounce`: true for the reflect branch,
    // including TIR (`inside_gem` unchanged, no extraordinary update), false for transmit
    // (`inside_gem` flips).
    let was_internal_reflection = pre_bounce_inside_gem
        && !has_extraordinary_update
        && ((*s).inside_gem == pre_bounce_inside_gem);
    if (is_anisotropic && was_internal_reflection) {
        // No stokes or path_pdf scaling. This relabels the eigenmode for the next bounce and
        // does not split the ray (see `internal_mode_coupling_draw`).
        (*s).is_extraordinary = internal_mode_coupling_draw(
            c_axis, is_biaxial, current_plane_normal, new_dir,
            RAY_STOKES[0].x, RAY_STOKES[0].y, RAY_STOKES[0].z, false, 0.0, seed0, bounce,
        );
    }
    return PHASE_NEXT;
}

// Arm 2: Forced TIR bounce.
fn bounce_arm_tir_core(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    bounce: u32,
    seed0: u32,
    observer: vec3<f32>,
) -> u32 {
    let idx = bounce_arm_index(s, h, rc);
    let hit_point = (*h).hit_point;
    let normal = (*h).shading_normal;
    let wave_dir_at_bounce = (*h).wave_dir_at_bounce;
    let is_anisotropic = rc.is_anisotropic;
    let is_biaxial = rc.is_biaxial;
    let c_axis = rc.c_axis;
    let n_alpha_hero = rc.n_alpha_hero;
    let n_beta_hero = rc.n_beta_hero;
    let n_gamma_hero = rc.n_gamma_hero;
    let biax_ax0 = rc.biax_ax0;
    let biax_ax1 = rc.biax_ax1;
    let biax_ax2 = rc.biax_ax2;
    let current_plane_normal = (*s).prev_plane_normal;
    let cos_i = idx.cos_i;
    let sin_i = idx.sin_i;
    let uframe = idx.uframe;
    let n_o_hero = idx.n_o_hero;
    let n_e_hero = idx.n_e_hero;
    let uniaxial_nondegenerate = idx.uniaxial_nondegenerate;

    // Hero forced TIR has probability 1, so no pdf division. The uniaxial branch is the
    // Lekner 1991 closed-form o/e-coupled TIR reflectance, matching `apply_tir_bounce` on the
    // CPU. At a wave normal parallel to the optic axis `uniaxial_nondegenerate` is false, and
    // the scalar branch below runs, as in `apply_tir_bounce`. `tir_exact_p_o` is the hero's
    // `R_o/(R_o+R_e)`, passed to `internal_mode_coupling_draw` as the CPU's `exact_p_o`.
    var tir_exact_p_o: f32 = 0.5;
    if (uniaxial_nondegenerate) {
        for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
            let n_inc_k = select(1.0, IDX_N_MEDIUM[k], (*s).inside_gem);
            let n_trans_k = select(IDX_N_MEDIUM[k], 1.0, (*s).inside_gem);
            let eta_k = n_inc_k / n_trans_k;
            let sin2_t_k = eta_k * eta_k * fma(-cos_i, cos_i, 1.0);
            // Past its own critical angle a channel reflects all of its energy: the transmitted
            // wave is evanescent, so the solve's total reflectance is exactly 1 and is not
            // computed (Stokes and path_pdf are left as they are). The hero still solves, for
            // the mode-coupling probability `tir_exact_p_o`. Mirrors `apply_tir_bounce`.
            if (sin2_t_k > 1.0 && k != 0u) {
                continue;
            }
            let sol = internal_solve(n_inc_k, HOIST_N_O[k], IDX_N_E_RAW[k], c_axis, uframe, !(*s).is_extraordinary);
            let flux_inc = max(sol.flux_inc, 1e-12);
            let ro_pow = cplx_norm_sqr(sol.r_o) * sol.flux_ro;
            let re_pow = cplx_norm_sqr(sol.r_e) * sol.flux_re;
            if (sin2_t_k <= 1.0) {
                let r_total_k = min((ro_pow + re_pow) / flux_inc, 1.0);
                RAY_STOKES[k] = RAY_STOKES[k] * r_total_k;
                // Exit collection follows its chain with probability one: no branch factor
                // (`dispatch_bounce` puts the densities back after `apply_tir_bounce`).
                if (!collect_on) {
                    RAY_PATH_PDF[k] = RAY_PATH_PDF[k] * clamp(r_total_k, 1e-4, 1.0 - 1e-4);
                }
            }
            if (k == 0u) {
                tir_exact_p_o = ro_pow / max(ro_pow + re_pow, 1e-12);
            }
        }
    } else {
        for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
            let n1k = select(1.0, IDX_N_MEDIUM[k], (*s).inside_gem);
            let n2k = select(IDX_N_MEDIUM[k], 1.0, (*s).inside_gem);
            let etak = n1k / n2k;
            let sin2_t_k = etak * etak * fma(-cos_i, cos_i, 1.0);
            if (sin2_t_k > 1.0) {
                let delta_k = tir_phase_delta(n1k, cos_i, sin_i);
                RAY_STOKES[k] = mueller_tir_retardation(delta_k) * RAY_STOKES[k];
            } else {
                let cos_t_k = sqrt(max(1.0 - sin2_t_k, 0.0));
                let r_s_k = fma(n2k, -cos_t_k, n1k * cos_i) / fma(n2k, cos_t_k, n1k * cos_i);
                let r_p_k = fma(n1k, -cos_t_k, n2k * cos_i) / fma(n1k, cos_t_k, n2k * cos_i);
                RAY_STOKES[k] = mueller_fresnel_reflection(r_s_k, r_p_k) * RAY_STOKES[k];
                let r_unpol_k = clamp(0.5 * fma(r_p_k, r_p_k, r_s_k * r_s_k), R_UNPOL_MIN, R_UNPOL_MAX);
                // No branch factor under exit collection, as in the uniaxial loop above.
                if (!collect_on) {
                    RAY_PATH_PDF[k] = RAY_PATH_PDF[k] * r_unpol_k;
                }
            }
        }
    }
    // Reflects the wave normal `k`.
    let k_prime = wave_dir_at_bounce - 2.0 * dot(wave_dir_at_bounce, normal) * normal;
    (*s).k = k_prime;

    // TIR is always an internal reflection (`n1 > n2` for the hero
    // channel implies `(*inside_gem)`, exactly as on the CPU side).
    if (is_anisotropic) {
        // `has_exact_p_o` is `uniaxial_nondegenerate`. `tir_exact_p_o` is solved only when that
        // branch ran. At the degenerate limit it keeps its default 0.5, which must not count as
        // exact. The CPU returns `exact_p_o: None` there, so the polarization heuristic runs.
        // No stokes or path_pdf scaling: this is a relabeling, not a split.
        (*s).is_extraordinary = internal_mode_coupling_draw(
            c_axis, is_biaxial, current_plane_normal, k_prime,
            RAY_STOKES[0].x, RAY_STOKES[0].y, RAY_STOKES[0].z, uniaxial_nondegenerate, tir_exact_p_o, seed0, bounce,
        );
    }
    // The energy direction `S'` of the reflected wave: `poynting_dir_for_mode` for `k'` and the
    // mode label the coupling draw above left (`dispatch_bounce` takes it after
    // `maybe_apply_internal_mode_coupling`).
    let s_prime = poynting_dir_for_mode(
        is_anisotropic, is_biaxial, (*s).inside_gem, (*s).is_extraordinary, k_prime, c_axis,
        n_o_hero, n_e_hero, n_alpha_hero, n_beta_hero, n_gamma_hero, biax_ax0, biax_ax1, biax_ax2,
    );
    (*s).origin = hit_point + s_prime * RAY_EPS;
    (*s).dir = s_prime;
    return PHASE_NEXT;
}

// The factor an exit-collection mirror leaf takes: the surface glare at bounce 0, else 1.
fn collect_surface_leaf_scale(bounce: u32) -> f32 {
    var scale: f32 = 1.0;
    if (bounce == 0u && params.surface_glare < 1.0) {
        scale = params.surface_glare;
    }
    return scale;
}

// The hero's (channel 0's) entry decision at an air-to-crystal interface: its Fresnel branch
// probability, the drawn mode with that mode's selection probability, and the mode's refracted
// wave normal and energy direction.
struct UniEntryHero {
    pair: EntryPairResultW,
    r_branch: f32,
    inc_flux: f32,
    use_extraordinary: bool,
    p_mode_frac: f32,
    n2_dir: f32,
    refr_wave_dir: vec3<f32>,
    final_refr_dir: vec3<f32>,
    p_axis_transmitted: vec3<f32>,
}

// The hero's decision from its solved entry pair. The pair is a pure function of the stored
// ray, so the event wavefront's transmit kernel repeats it.
fn uni_entry_hero_from_pair(
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    idx: IndexSetup,
    pair_hero: EntryPairResultW,
    bounce: u32,
    seed0: u32,
) -> UniEntryHero {
    let normal = (*h).shading_normal;
    let wave_dir_at_bounce = (*h).wave_dir_at_bounce;
    let c_axis = rc.c_axis;
    let cos_i = idx.cos_i;
    let uframe = idx.uframe;
    let n_o_hero = idx.n_o_hero;
    let n_e_hero = idx.n_e_hero;
    let n1 = idx.n1;
    let n2 = idx.n2;
    let sol_s_hero = pair_hero.s_sol;
    let sol_p_hero = pair_hero.p_sol;
    let reflect_mueller_hero = jones_to_mueller(sol_s_hero.r_s, sol_p_hero.r_s, sol_s_hero.r_p, sol_p_hero.r_p);
    let entry_r_branch = clamp(reflect_mueller_hero[0][0], R_UNPOL_SELECT_MIN, R_UNPOL_SELECT_MAX);
    let entry_inc_flux = 0.5 * uframe.cos_i;
    let p_o_raw = mode_power(sol_s_hero.t_o, sol_p_hero.t_o, sol_s_hero.flux_o, entry_inc_flux, RAY_STOKES[0]);
    let p_e_raw = mode_power(sol_s_hero.t_e, sol_p_hero.t_e, sol_s_hero.flux_e, entry_inc_flux, RAY_STOKES[0]);
    let p_o_hero = clamp(p_o_raw / max(p_o_raw + p_e_raw, 1e-12), R_UNPOL_SELECT_MIN, R_UNPOL_SELECT_MAX);
    let entry_mode_split_rand = unit_from_u32(discrete_draw(seed0, bounce, BIREFRINGENT_SPLIT_STREAM));
    let use_extraordinary_entry = entry_mode_split_rand < (1.0 - p_o_hero);
    var p_mode_hero_frac = p_o_hero;
    if (use_extraordinary_entry) {
        p_mode_hero_frac = 1.0 - p_o_hero;
    }

    let n2_hero_dir_e = select(n_o_hero, n2, use_extraordinary_entry);
    let eta_dir_e = n1 / n2_hero_dir_e;
    let sin2_t_dir_e = min(eta_dir_e * eta_dir_e * fma(-cos_i, cos_i, 1.0), 1.0);
    let cos_t_dir_e = sqrt(max(1.0 - sin2_t_dir_e, 0.0));
    let refr_wave_dir_e = normalize(eta_dir_e * wave_dir_at_bounce + fma(eta_dir_e, cos_i, -cos_t_dir_e) * normal);
    var final_refr_dir_e = refr_wave_dir_e;
    if (use_extraordinary_entry) {
        final_refr_dir_e = extraordinary_poynting_dir(refr_wave_dir_e, c_axis, n_o_hero, n_e_hero);
    }
    let p_axis_transmitted = cross(refr_wave_dir_e, uframe.s_axis);
    return UniEntryHero(
        pair_hero, entry_r_branch, entry_inc_flux, use_extraordinary_entry, p_mode_hero_frac,
        n2_hero_dir_e, refr_wave_dir_e, final_refr_dir_e, p_axis_transmitted,
    );
}

// The energy direction of channel `k`'s refracted wave: the wave normal for the ordinary mode,
// the extraordinary Poynting direction for the extraordinary one.
fn uni_entry_channel_dir(
    k: u32,
    refr_wave_dir_k: vec3<f32>,
    use_extraordinary_entry: bool,
    c_axis: vec3<f32>,
) -> vec3<f32> {
    var final_dir_k = refr_wave_dir_k;
    if (use_extraordinary_entry) {
        let n_e_eff_k = IDX_N_E_RAW[k];
        final_dir_k = extraordinary_poynting_dir(refr_wave_dir_k, c_axis, HOIST_N_O[k], n_e_eff_k);
    }
    return final_dir_k;
}

// The matched channel's transmission: its incident Stokes state goes to the mode's projected
// deposit, and its density takes the transmit factor. `pair_k` is the channel's entry pair.
fn uni_entry_deposit(
    k: u32,
    pair_k: EntryPairResultW,
    uframe: UniaxialFrameW,
    mueller_k: mat4x4<f32>,
    hero: UniEntryHero,
    entry_t_div: f32,
) {
    var t_s_row = pair_k.s_sol.t_o;
    var t_p_row = pair_k.p_sol.t_o;
    var flux_k = pair_k.s_sol.flux_o;
    var mode_dir = pair_k.s_sol.o_hat;
    if (hero.use_extraordinary) {
        t_s_row = pair_k.s_sol.t_e;
        t_p_row = pair_k.p_sol.t_e;
        flux_k = pair_k.s_sol.flux_e;
        mode_dir = pair_k.s_sol.e_hat;
    }
    let p_mode_k = mode_power(t_s_row, t_p_row, flux_k, hero.inc_flux, RAY_STOKES[k]);
    let deposit_i = p_mode_k / hero.p_mode_frac;
    let azimuth = azimuth2_in_frame(mode_dir, uframe.s_axis, hero.p_axis_transmitted);
    RAY_STOKES[k] = vec4<f32>(deposit_i, deposit_i * azimuth.x, deposit_i * azimuth.y, 0.0) * (1.0 / (1.0 - entry_t_div));

    let t_unpol_k = clamp(1.0 - mueller_k[0][0], 1e-4, 1.0 - 1e-4);
    if (!collect_on) {
        RAY_PATH_PDF[k] = RAY_PATH_PDF[k] * t_unpol_k;
    }
}

// Arm 3: Uniaxial entry bounce.
fn bounce_arm_uni_entry_core(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    bounce: u32,
    seed0: u32,
    observer: vec3<f32>,
) -> u32 {
    let idx = bounce_arm_index(s, h, rc);
    // ---- ENTRY: mirrors apply_uniaxial_entry_bounce ----
    let n_e_hero_solve = IDX_N_E_RAW[0];
    let pair_hero = entry_solve_pair_with_incidence(idx.uinc_frame, 1.0, idx.n_o_hero, n_e_hero_solve, rc.c_axis, idx.uframe);
    let hero = uni_entry_hero_from_pair(h, rc, idx, pair_hero, bounce, seed0);
    let entry_rng_bounce = unit_from_u32(discrete_draw(seed0, bounce, FRESNEL_BRANCH_STREAM));
    // Exit collection (`apply_uniaxial_entry_collect`): no reflect-vs-transmit draw. The path
    // takes the transmit branch undivided, and the mirror reflection of every channel is staged
    // as a leaf there.
    if (!collect_on && entry_rng_bounce < hero.r_branch) {
        uni_entry_reflect(s, h, rc, idx, hero);
    } else {
        uni_entry_transmit(s, h, rc, idx, bounce, hero);
    }
    return PHASE_NEXT;
}

// The reflect branch of the uniaxial entry: each channel applies its own entry Mueller matrix,
// divided by the hero's selection probability.
fn uni_entry_reflect(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    idx: IndexSetup,
    hero: UniEntryHero,
) {
    let hit_point = (*h).hit_point;
    let normal = (*h).shading_normal;
    let wave_dir_at_bounce = (*h).wave_dir_at_bounce;
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        // Channel 0 is the hero. `pair_hero` was solved with the same arguments, so it is
        // reused.
        var pair_k = hero.pair;
        if (k != 0u) {
            pair_k = entry_solve_pair_with_incidence(idx.uinc_frame, 1.0, HOIST_N_O[k], IDX_N_E_RAW[k], rc.c_axis, idx.uframe);
        }
        let mueller_k = jones_to_mueller(pair_k.s_sol.r_s, pair_k.p_sol.r_s, pair_k.s_sol.r_p, pair_k.p_sol.r_p);
        let r_unpol_k = clamp(mueller_k[0][0], 1e-4, 1.0 - 1e-4);
        RAY_STOKES[k] = (mueller_k * RAY_STOKES[k]) * (1.0 / hero.r_branch);
        RAY_PATH_PDF[k] = RAY_PATH_PDF[k] * r_unpol_k;
    }
    let new_k_e = wave_dir_at_bounce - 2.0 * dot(wave_dir_at_bounce, normal) * normal;
    (*s).origin = hit_point + new_k_e * RAY_EPS;
    (*s).dir = new_k_e;
    (*s).k = new_k_e;
}

// The transmit branch of the uniaxial entry (air to crystal).
fn uni_entry_transmit(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    idx: IndexSetup,
    bounce: u32,
    hero: UniEntryHero,
) {
    let hit_point = (*h).hit_point;
    let normal = (*h).shading_normal;
    let wave_dir_at_bounce = (*h).wave_dir_at_bounce;
    let c_axis = rc.c_axis;
    let cos_i = idx.cos_i;
    let uframe = idx.uframe;
    let uinc_frame = idx.uinc_frame;
    let n_o_hero = idx.n_o_hero;
    let n_e_hero = idx.n_e_hero;
    let n1 = idx.n1;
    let use_extraordinary_entry = hero.use_extraordinary;
    let n2_hero_dir_e = hero.n2_dir;
    let final_refr_dir_e = hero.final_refr_dir;
    // `entry_t_div` is the `r_branch` of the transmit loop, zero under collection, and the loop
    // leaves the densities as they are. A leaf of the last iteration earns nothing, as on the
    // CPU (`ExitCollect::credit`).
    let entry_t_div = select(hero.r_branch, 0.0, collect_on);
    let entry_leaf_on = collect_on && bounce + 1u < params.max_bounces;
    let entry_leaf_scale = collect_surface_leaf_scale(bounce);
    let entry_mirror_dir = wave_dir_at_bounce - 2.0 * dot(wave_dir_at_bounce, normal) * normal;

    // Interior dispersive event (air to crystal). A channel whose direction disagrees with
    // the hero keeps `path_pdf` accumulating through its own `t_unpol_k`, and `compat` is
    // narrowed below. No split. See `apply_uniaxial_entry_transmit_channels` on the CPU.
    // Bit k: channel k refracted (`EXIT_DIRS[k]` holds its direction); that direction
    // matches the hero's. `narrow_compat` reads only the slots whose bit is set.
    var entry_dirs_valid: u32 = 0u;
    var entry_hero_match: u32 = 0u;
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        let n_o_k = HOIST_N_O[k];
        // The incident state, for the mirror leaf of exit collection.
        let entry_stokes_k = RAY_STOKES[k];
        var n2k_dir = n_o_k;
        if (use_extraordinary_entry) {
            n2k_dir = IDX_N_EFF[k];
        }
        let eta_dir_k = n1 / n2k_dir;
        let sin2_t_k = eta_dir_k * eta_dir_k * fma(-cos_i, cos_i, 1.0);
        if (sin2_t_k > 1.0) {
            RAY_STOKES[k] = RAY_STOKES[k] * 0.0;
            RAY_PATH_PDF[k] = 0.0;
            continue;
        }
        let cos_t_k = sqrt(max(1.0 - sin2_t_k, 0.0));
        let refr_wave_dir_k = normalize(eta_dir_k * wave_dir_at_bounce + fma(eta_dir_k, cos_i, -cos_t_k) * normal);
        let final_dir_k = uni_entry_channel_dir(k, refr_wave_dir_k, use_extraordinary_entry, c_axis);
        EXIT_DIRS[k] = final_dir_k;
        entry_dirs_valid = entry_dirs_valid | (1u << k);
        let direction_matches_entry = directions_match(final_dir_k, final_refr_dir_e);
        entry_hero_match = entry_hero_match | (u32(direction_matches_entry) << k);
        if (!direction_matches_entry) {
            RAY_STOKES[k] = RAY_STOKES[k] * 0.0;
            // technique k stays a live member of every compatible
            // channel's MIS family -- keep its own entry-transmit
            // density accumulating (the SAME t_unpol_k the matching
            // branch below folds in); only its radiance ends here.
            var pair_k_mm = hero.pair;
            if (k != 0u) {
                pair_k_mm = entry_solve_pair_with_incidence(uinc_frame, 1.0, n_o_k, IDX_N_E_RAW[k], c_axis, uframe);
            }
            let mueller_k_mm = jones_to_mueller(pair_k_mm.s_sol.r_s, pair_k_mm.p_sol.r_s, pair_k_mm.s_sol.r_p, pair_k_mm.p_sol.r_p);
            let t_unpol_k_mm = clamp(1.0 - mueller_k_mm[0][0], 1e-4, 1.0 - 1e-4);
            if (!collect_on) {
                RAY_PATH_PDF[k] = RAY_PATH_PDF[k] * t_unpol_k_mm;
            }
            if (entry_leaf_on) {
                collect_stage_leaf(
                    h, k, entry_mirror_dir, (mueller_k_mm * entry_stokes_k).x,
                    collect_leaf_weight(RAY_COMPAT[k], 0xFFu) * entry_leaf_scale,
                );
            }
            continue;
        }
        var pair_k = hero.pair;
        if (k != 0u) {
            pair_k = entry_solve_pair_with_incidence(uinc_frame, 1.0, n_o_k, IDX_N_E_RAW[k], c_axis, uframe);
        }
        let mueller_k = jones_to_mueller(pair_k.s_sol.r_s, pair_k.p_sol.r_s, pair_k.s_sol.r_p, pair_k.p_sol.r_p);
        uni_entry_deposit(k, pair_k, uframe, mueller_k, hero, entry_t_div);
        if (entry_leaf_on) {
            collect_stage_leaf(
                h, k, entry_mirror_dir, (mueller_k * entry_stokes_k).x,
                collect_leaf_weight(RAY_COMPAT[k], 0xFFu) * entry_leaf_scale,
            );
        }
    }
    narrow_compat(entry_dirs_valid, entry_hero_match);
    (*s).origin = hit_point + final_refr_dir_e * RAY_EPS;
    (*s).dir = final_refr_dir_e;
    (*s).k = hero.refr_wave_dir;
    (*s).inside_gem = true;
    (*s).is_extraordinary = use_extraordinary_entry;
}
