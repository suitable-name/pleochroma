// Uniaxial entry arm, transmit half (see `ew_arm_uni_entry.wgsl` for the split). It takes the rays
// the reflect half parked (`TAG_UNI_ENTRY_TRANSMIT`), repeats the hero's entry solve (a pure
// function of the stored ray, so the same numbers) and runs the transmit branch of
// `bounce_arm_uni_entry_core`. The surface-finish correction follows in `ew_arm_uni_entry_finish`:
// the Adreno 740 driver does not link this kernel with it.
//
// The kernel has one solver call site. Each channel's entry pair is solved once and serves the
// direction-mismatch bookkeeping and the matched transmission; it is a pure function of the
// channel's indices, so solving it at the top of the iteration changes no value. Channel 0's pair
// is the hero's (the arguments are identical), so the first iteration draws the hero's mode from
// it before it runs channel 0 (`uni_entry_hero_from_pair`, the helper of `uni_entry_transmit`).

// The transmit branch of `bounce_arm_uni_entry_core`.
fn ew_uni_entry_transmit(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    bounce: u32,
    seed0: u32,
) {
    let idx = bounce_index_setup(s, h, rc);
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

    // ---- ENTRY: mirrors apply_uniaxial_entry_bounce ----
    // Exit collection (`apply_uniaxial_entry_collect`, as in `bounce_arm_uni_entry_core`): no
    // reflect-vs-transmit draw. The mirror reflection of every channel is staged as a leaf (its
    // own `R_k`-weighted state, nothing divided out, times the surface glare at bounce 0) and
    // the path takes the transmit branch undivided: `entry_t_div` is the `r_branch` of the
    // transmit loop, zero under collection, and the loop leaves the densities as they are. A
    // leaf of the last iteration earns nothing, as on the CPU (`ExitCollect::credit`).
    let entry_leaf_on = collect_on && bounce + 1u < params.max_bounces;
    let entry_leaf_scale = collect_surface_leaf_scale(bounce);
    let entry_mirror_dir = wave_dir_at_bounce - 2.0 * dot(wave_dir_at_bounce, normal) * normal;

    // The hero's decision, set from channel 0's pair in the first iteration below.
    var hero = UniEntryHero();
    var entry_t_div: f32 = 0.0;
    var use_extraordinary_entry = false;
    var n2_hero_dir_e: f32 = 0.0;
    var final_refr_dir_e = vec3<f32>(0.0, 0.0, 0.0);

    // Interior dispersive event (air -> crystal entry): a mismatched channel keeps `RAY_PATH_PDF`
    // accumulating through this event's own `t_unpol_k` and narrows `compat` below, with no split.
    // See `bounce_arm_uni_entry_core` and the CPU `apply_uniaxial_entry_transmit_channels`.
    // Bit k: channel k refracted (`EXIT_DIRS[k]` holds its direction); that direction matches
    // the hero's. `narrow_compat` reads only the slots whose bit is set.
    var entry_dirs_valid: u32 = 0u;
    var entry_hero_match: u32 = 0u;
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        let n_o_k = HOIST_N_O[k];
        // The entry pair of channel k; channel 0's arguments are the hero's (`n_o_hero ==
        // HOIST_N_O[0]`, and the hero solves with `IDX_N_E_RAW[0]`).
        let pair_k = entry_solve_pair_with_incidence(uinc_frame, 1.0, n_o_k, IDX_N_E_RAW[k], c_axis, uframe);
        if (k == 0u) {
            hero = uni_entry_hero_from_pair(h, rc, idx, pair_k, bounce, seed0);
            use_extraordinary_entry = hero.use_extraordinary;
            n2_hero_dir_e = hero.n2_dir;
            final_refr_dir_e = hero.final_refr_dir;
            entry_t_div = select(hero.r_branch, 0.0, collect_on);
        }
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
        let mueller_k = jones_to_mueller(pair_k.s_sol.r_s, pair_k.p_sol.r_s, pair_k.s_sol.r_p, pair_k.p_sol.r_p);
        if (entry_leaf_on) {
            // The mirror leaf of channel k, from its incident state (nothing below has run yet).
            collect_stage_leaf(
                h, k, entry_mirror_dir, (mueller_k * RAY_STOKES[k]).x,
                collect_leaf_weight(RAY_COMPAT[k], 0xFFu) * entry_leaf_scale,
            );
        }
        if (!direction_matches_entry) {
            RAY_STOKES[k] = RAY_STOKES[k] * 0.0;
            // Channel k stays a live member of the compatible channels' MIS family: its
            // entry-transmit density still accumulates (same `t_unpol_k` as the matching branch);
            // only its radiance ends here.
            let t_unpol_k_mm = clamp(1.0 - mueller_k[0][0], 1e-4, 1.0 - 1e-4);
            if (!collect_on) {
                RAY_PATH_PDF[k] = RAY_PATH_PDF[k] * t_unpol_k_mm;
            }
            continue;
        }
        uni_entry_deposit(k, pair_k, uframe, mueller_k, hero, entry_t_div);
    }
    narrow_compat(entry_dirs_valid, entry_hero_match);
    (*s).origin = hit_point + final_refr_dir_e * RAY_EPS;
    (*s).dir = final_refr_dir_e;
    (*s).k = hero.refr_wave_dir;
    (*s).inside_gem = true;
    (*s).is_extraordinary = use_extraordinary_entry;
}

@compute @workgroup_size(64)
fn ew_arm_uni_entry_transmit(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= ew.chunk_rays) {
        return;
    }
    let core = &ray_core[i];
    if ((*core).ray_meta.z != TAG_UNI_ENTRY_TRANSMIT) {
        return;
    }

    var s = ew_load(i);
    var h = ew_hit_load(i);
    let rc = transport_hoist_ray_constants(HOIST_INDICES);
    let seed0 = (*core).ray_meta.y;

    ew_uni_entry_transmit(&s, &h, rc, ew.bounce, seed0);
    ew_store(i, s);
    ew_hit_store(i, h);
    // `ew_arm_uni_entry_finish` applies the surface-finish correction and routes the ray.
    ew_set_tag(i, TAG_UNI_ENTRY_FINISH);
}
