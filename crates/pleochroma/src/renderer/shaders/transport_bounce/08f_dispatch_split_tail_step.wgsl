// The four non-frosted arms, each followed by the surface-finish correction of a polish with
// roughness (`surface_finish_event`, `08c_surface.wgsl`). The correction is a no-op for every
// other event, so an ideal scene is untouched. The arms themselves are the `*_core` functions;
// the megakernel's dispatcher below and the event wavefront's arm kernels both call these
// wrappers.
fn bounce_arm_tir(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    bounce: u32,
    seed0: u32,
    observer: vec3<f32>,
) -> u32 {
    let r = bounce_arm_tir_core(s, h, rc, bounce, seed0, observer);
    surface_finish_event(s, h, rc, bounce, seed0);
    return r;
}

fn bounce_arm_uni_entry(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    bounce: u32,
    seed0: u32,
    observer: vec3<f32>,
) -> u32 {
    let r = bounce_arm_uni_entry_core(s, h, rc, bounce, seed0, observer);
    surface_finish_event(s, h, rc, bounce, seed0);
    return r;
}

fn bounce_arm_uni_internal(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    bounce: u32,
    seed0: u32,
    observer: vec3<f32>,
) -> u32 {
    let r = bounce_arm_uni_internal_core(s, h, rc, bounce, seed0, observer);
    surface_finish_event(s, h, rc, bounce, seed0);
    return r;
}

fn bounce_arm_generic(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    bounce: u32,
    seed0: u32,
    observer: vec3<f32>,
) -> u32 {
    if (rc.is_anisotropic) {
        let r = bounce_arm_crystal(s, h, rc, bounce, seed0);
        surface_finish_event(s, h, rc, bounce, seed0);
        return r;
    }
    let r = bounce_arm_generic_core(s, h, rc, bounce, seed0, observer);
    surface_finish_event(s, h, rc, bounce, seed0);
    return r;
}

// Arm dispatcher based on h.arm selected in surface phase.
fn bounce_run_arm(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    bounce: u32,
    seed0: u32,
    observer: vec3<f32>,
) -> u32 {
    if ((*h).arm == ARM_FROSTED) {
        return bounce_arm_frosted(s, h, rc, bounce, seed0, observer);
    } else if ((*h).arm == ARM_TIR) {
        return bounce_arm_tir(s, h, rc, bounce, seed0, observer);
    } else if ((*h).arm == ARM_UNI_ENTRY) {
        return bounce_arm_uni_entry(s, h, rc, bounce, seed0, observer);
    } else if ((*h).arm == ARM_UNI_INTERNAL) {
        return bounce_arm_uni_internal(s, h, rc, bounce, seed0, observer);
    } else if ((*h).arm == ARM_GENERIC) {
        return bounce_arm_generic(s, h, rc, bounce, seed0, observer);
    }
    return PHASE_NEXT;
}

// Resolve deferred exit splits.
fn bounce_resolve_splits(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    observer: vec3<f32>,
) -> u32 {
    let mask = (*h).split_mask;
    if (mask != 0u) {
        for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
            if ((mask & (1u << k)) != 0u) {
                // Exit collection: the slot holds a collected leaf, not a staged split. It is
                // resolved through the same lookup into an emptied slot and added to `nee_xyz`
                // at once as a plain comb term (`integrate_collected_to_xyz`): a leaf is final,
                // whatever happens to the path afterwards.
                let staged_k = RAY_SPLIT_RADIANCE[k];
                if (collect_on) {
                    RAY_SPLIT_RADIANCE[k] = 0.0;
                }
                RAY_SPLIT_RADIANCE[k] = try_split_exit_channel(
                    RAY_SPLIT_RADIANCE[k],
                    (*h).hit_point,
                    RAY_LAMBDAS[k],
                    HIT_SPLIT_DIR[k].xyz,
                    HIT_SPLIT_DIR[k].w,
                    rc.studio_key_dir,
                    rc.studio_fill_dir,
                    rc.studio_sin_lp,
                    observer,
                    (*h).split_mis_weight,
                );
                if (collect_on) {
                    (*s).nee_xyz = (*s).nee_xyz
                        + cie_1931_cmf(RAY_LAMBDAS[k]) * (RAY_SPLIT_RADIANCE[k] * NORM_FACTOR);
                    RAY_SPLIT_RADIANCE[k] = staged_k;
                }
            }
        }
    }
    return PHASE_NEXT;
}

// Tail phase: surface glare and Russian roulette.
fn bounce_tail(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    bounce: u32,
    seed0: u32,
) -> u32 {
    // Surface glare: at the camera path's first event on a polished facet the ray is outside
    // the stone, so only the specular reflection arrives. Skipped at 1.0 and for frosted
    // facets, which keeps those cases bit-identical.
    if (bounce == 0u && !(*s).inside_gem && !surf_is_ground((*h).finish) && params.surface_glare < 1.0) {
        for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
            RAY_STOKES[k] = RAY_STOKES[k] * params.surface_glare;
        }
    }

    if (collect_on) {
        // Exit collection (`apply_collect_roulette`): the chain's weights are physical, so
        // nothing happens while the largest channel intensity is at least the floor; below it
        // the path survives with probability `intensity / floor`, at every bounce.
        var collect_max: f32 = 0.0;
        for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
            collect_max = max(collect_max, max(RAY_STOKES[k].x, 0.0));
        }
        if (collect_max >= COLLECT_ROULETTE_FLOOR) {
            return PHASE_NEXT;
        }
        let collect_q = collect_max / COLLECT_ROULETTE_FLOOR;
        let collect_rand = unit_from_u32(discrete_draw(seed0, bounce, RUSSIAN_ROULETTE_STREAM));
        if (collect_q <= 0.0 || collect_rand > collect_q) {
            return PHASE_TERMINATE;
        }
        for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
            RAY_STOKES[k] = RAY_STOKES[k] * (1.0 / collect_q);
            RAY_SPLIT_RADIANCE[k] = RAY_SPLIT_RADIANCE[k] / collect_q;
        }
        return PHASE_NEXT;
    }

    if (bounce > 4u) {
        var max_intensity: f32 = 0.0;
        for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
            max_intensity = max(max_intensity, max(RAY_STOKES[k].x, 0.0));
        }
        let q = clamp(max_intensity, RR_FLOOR, 1.0);
        let rr_rand = unit_from_u32(discrete_draw(seed0, bounce, RUSSIAN_ROULETTE_STREAM));
        if (rr_rand > q) {
            return PHASE_TERMINATE;
        }
        // `RAY_SPLIT_RADIANCE` gets the same `1/q` rescale as `RAY_STOKES`, as in CPU
        // `apply_russian_roulette`.
        for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
            RAY_STOKES[k] = RAY_STOKES[k] * (1.0 / q);
            RAY_SPLIT_RADIANCE[k] = RAY_SPLIT_RADIANCE[k] / q;
        }
    }

    return PHASE_NEXT;
}

// One bounce of the shared transport bounce loop. Composition of the phase functions.
fn transport_bounce_step(
    bounce: u32,
    seed0: u32,
    rc: RayConstants,
    observer: vec3<f32>,
    current_origin: ptr<function, vec3<f32>>,
    current_dir: ptr<function, vec3<f32>>,
    current_k: ptr<function, vec3<f32>>,
    inside_gem: ptr<function, bool>,
    is_extraordinary: ptr<function, bool>,
    prev_plane_normal: ptr<function, vec3<f32>>,
    have_prev_plane_normal: ptr<function, bool>,
    nee_xyz: ptr<function, vec3<f32>>,
    path_escaped: ptr<function, bool>,
    pending_light_mis: ptr<function, f32>,
    pending_light_mis_dir: ptr<function, vec3<f32>>,
) -> u32 {
    var s = bounce_ray_from_pointers(
        current_origin, current_dir, current_k, prev_plane_normal, pending_light_mis_dir, nee_xyz,
        pending_light_mis, inside_gem, is_extraordinary, have_prev_plane_normal, path_escaped,
    );
    var h = bounce_hit_blank();

    var r = bounce_extend(&s, &h, rc, bounce, seed0, observer);
    if (r == PHASE_NEXT) { r = bounce_scatter(&s, &h, rc, bounce, seed0, observer); }
    if (r == PHASE_NEXT) { r = bounce_surface(&s, &h, rc, bounce, seed0, observer); }
    if (r == PHASE_NEXT) { r = bounce_run_arm(&s, &h, rc, bounce, seed0, observer); }
    if (r == PHASE_NEXT) { r = bounce_resolve_splits(&s, &h, rc, observer); }
    if (r == PHASE_NEXT) { r = bounce_tail(&s, &h, rc, bounce, seed0); }

    bounce_ray_to_pointers(
        s, current_origin, current_dir, current_k, prev_plane_normal, pending_light_mis_dir, nee_xyz,
        pending_light_mis, inside_gem, is_extraordinary, have_prev_plane_normal, path_escaped,
    );

    if (r == PHASE_TERMINATE) {
        return BOUNCE_STATUS_TERMINATE;
    }
    return BOUNCE_STATUS_CONTINUE;
}

// First half of a bounce in the gated loop (`GATED_LOOP`, `transport_main`): extend, scatter
// and surface, as `transport_bounce_step` runs them. A total internal reflection finishes
// the bounce here. Any other arm is parked: the bounce copies what the arm needs into `park`,
// writes the ray back and returns `BOUNCE_STATUS_PARKED`. This lets the parked lanes of a
// warp reach `transport_bounce_back` together. `rc` carries the per-ray scalar constants.
fn transport_bounce_front(
    bounce: u32,
    seed0: u32,
    rc: RayConstants,
    observer: vec3<f32>,
    current_origin: ptr<function, vec3<f32>>,
    current_dir: ptr<function, vec3<f32>>,
    current_k: ptr<function, vec3<f32>>,
    inside_gem: ptr<function, bool>,
    is_extraordinary: ptr<function, bool>,
    prev_plane_normal: ptr<function, vec3<f32>>,
    have_prev_plane_normal: ptr<function, bool>,
    nee_xyz: ptr<function, vec3<f32>>,
    path_escaped: ptr<function, bool>,
    pending_light_mis: ptr<function, f32>,
    pending_light_mis_dir: ptr<function, vec3<f32>>,
    park: ptr<function, BouncePark>,
) -> u32 {
    var s = bounce_ray_from_pointers(
        current_origin, current_dir, current_k, prev_plane_normal, pending_light_mis_dir, nee_xyz,
        pending_light_mis, inside_gem, is_extraordinary, have_prev_plane_normal, path_escaped,
    );
    var h = bounce_hit_blank();

    var r = bounce_extend(&s, &h, rc, bounce, seed0, observer);
    if (r == PHASE_NEXT) { r = bounce_scatter(&s, &h, rc, bounce, seed0, observer); }
    if (r == PHASE_NEXT) { r = bounce_surface(&s, &h, rc, bounce, seed0, observer); }
    var parked = false;
    if (r == PHASE_NEXT) {
        if (h.arm != ARM_TIR) {
            (*park).pending = true;
            (*park).idx = h.idx;
            (*park).idx_valid = h.idx_valid;
            (*park).hit = h.hit;
            (*park).hit_point = h.hit_point;
            (*park).shading_normal = h.shading_normal;
            (*park).wave_dir_at_bounce = h.wave_dir_at_bounce;
            (*park).phase_pdf_this_check = h.phase_pdf_this_check;
            (*park).phase_dir_this_check = h.phase_dir_this_check;
            (*park).pre_bounce_inside_gem = h.pre_bounce_inside_gem;
            (*park).finish = h.finish;
            (*park).arm = h.arm;
            parked = true;
        } else {
            let r_arm = bounce_run_arm(&s, &h, rc, bounce, seed0, observer);
            r = r_arm;
            if (r == PHASE_NEXT) { r = bounce_resolve_splits(&s, &h, rc, observer); }
            if (r == PHASE_NEXT) { r = bounce_tail(&s, &h, rc, bounce, seed0); }
        }
    }

    bounce_ray_to_pointers(
        s, current_origin, current_dir, current_k, prev_plane_normal, pending_light_mis_dir, nee_xyz,
        pending_light_mis, inside_gem, is_extraordinary, have_prev_plane_normal, path_escaped,
    );

    if (parked) {
        return BOUNCE_STATUS_PARKED;
    }
    if (r == PHASE_TERMINATE) {
        return BOUNCE_STATUS_TERMINATE;
    }
    return BOUNCE_STATUS_CONTINUE;
}

// The gated megakernel loop's second half of a bounce: the arm, the deferred exit splits and the
// tail of the bounce `transport_bounce_front` parked. Rebuilds the `BounceHit` from `park`, so the
// arm takes the stored index setup (`bounce_arm_index`) and the `IDX_` tables of the parked
// bounce. Returns `BOUNCE_STATUS_CONTINUE` or
// `BOUNCE_STATUS_TERMINATE`, as `transport_bounce_step` does.
fn transport_bounce_back(
    bounce: u32,
    seed0: u32,
    rc: RayConstants,
    observer: vec3<f32>,
    current_origin: ptr<function, vec3<f32>>,
    current_dir: ptr<function, vec3<f32>>,
    current_k: ptr<function, vec3<f32>>,
    inside_gem: ptr<function, bool>,
    is_extraordinary: ptr<function, bool>,
    prev_plane_normal: ptr<function, vec3<f32>>,
    have_prev_plane_normal: ptr<function, bool>,
    nee_xyz: ptr<function, vec3<f32>>,
    path_escaped: ptr<function, bool>,
    pending_light_mis: ptr<function, f32>,
    pending_light_mis_dir: ptr<function, vec3<f32>>,
    park: BouncePark,
) -> u32 {
    var s = bounce_ray_from_pointers(
        current_origin, current_dir, current_k, prev_plane_normal, pending_light_mis_dir, nee_xyz,
        pending_light_mis, inside_gem, is_extraordinary, have_prev_plane_normal, path_escaped,
    );
    var h = bounce_hit_blank();
    h.hit = park.hit;
    h.hit_point = park.hit_point;
    h.shading_normal = park.shading_normal;
    h.wave_dir_at_bounce = park.wave_dir_at_bounce;
    h.phase_pdf_this_check = park.phase_pdf_this_check;
    h.phase_dir_this_check = park.phase_dir_this_check;
    h.pre_bounce_inside_gem = park.pre_bounce_inside_gem;
    h.finish = park.finish;
    h.arm = park.arm;
    h.idx = park.idx;
    h.idx_valid = park.idx_valid;

    let r_arm = bounce_run_arm(&s, &h, rc, bounce, seed0, observer);
    var r = r_arm;
    if (r == PHASE_NEXT) { r = bounce_resolve_splits(&s, &h, rc, observer); }
    if (r == PHASE_NEXT) { r = bounce_tail(&s, &h, rc, bounce, seed0); }

    bounce_ray_to_pointers(
        s, current_origin, current_dir, current_k, prev_plane_normal, pending_light_mis_dir, nee_xyz,
        pending_light_mis, inside_gem, is_extraordinary, have_prev_plane_normal, path_escaped,
    );

    if (r == PHASE_TERMINATE) {
        return BOUNCE_STATUS_TERMINATE;
    }
    return BOUNCE_STATUS_CONTINUE;
}
