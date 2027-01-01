// Shared polished-crystal bounce, used by all transport schedules.
var<private> CRYSTAL_WAVE_DIRS: array<vec3<f32>, 8> = array<vec3<f32>, 8>();

// The boundary solves of the path in this invocation that lost light (the GPU half of the CPU's
// `FieldSolveFailures`; the layout is decoded by `renderer::gpu::lost_light`): bits `2k..2k+1`
// count channel k's failed solves and stop at 3, bit `16 + k` says channel k had no incident
// flux. Every value fits 24 bits, so it survives the trip through an `f32` unchanged.
var<private> CRYSTAL_LOST: u32 = 0u;
// The tuples of the dispatch, set by a finalize kernel whose output has room for one word per
// tuple behind the XYZ triples; `transport_finalize_ray` writes `CRYSTAL_LOST` there. 0: the
// kernel's buffers have no tail and nothing is written.
var<private> CRYSTAL_TAIL_TUPLES: u32 = 0u;

fn crystal_note_lost(k: u32, outcome: u32) {
    if (outcome == CRYSTAL_SOLVE_FAILED) {
        if (((CRYSTAL_LOST >> (2u * k)) & 3u) < 3u) {
            CRYSTAL_LOST += 1u << (2u * k);
        }
    } else if (outcome == CRYSTAL_INCIDENT_NOT_FINITE) {
        CRYSTAL_LOST |= 1u << (16u + k);
    }
}

struct CrystalPlane {
    frame: mat3x3<f32>,
    axes: mat3x3<f32>,
    wave: vec3<f32>,
    inside: bool,
    second: bool,
    ordinary_extraordinary: bool,
    incident_e: vec3<f32>,
}

struct CrystalDraw {
    choice: u32,
    channel: CrystalChannel,
    probability: f32,
    exit_event: bool,
}

fn crystal_reference_paths() -> bool {
    return false; // CRYSTAL_REFERENCE_PATHS
}

fn crystal_plane(s: ptr<function, BounceRay>, h: ptr<function, BounceHit>, rc: RayConstants) -> CrystalPlane {
    let z = -normalize((*h).shading_normal);
    let wave = normalize((*h).wave_dir_at_bounce);
    let s_cross = cross((*s).prev_plane_normal, z);
    var x = stable_orthonormal_basis_t(z);
    if (dot(s_cross, s_cross) > 0.0) {
        x = normalize(s_cross);
    }
    let frame = mat3x3<f32>(x, cross(z, x), z);
    var axes = mat3x3<f32>(rc.biax_ax0, rc.biax_ax1, rc.biax_ax2);
    if (!rc.is_biaxial) {
        let c = normalize(rc.c_axis);
        let a = stable_orthonormal_basis_t(c);
        axes = mat3x3<f32>(a, cross(c, a), c);
    }
    let walk_off = cross(wave, (*s).dir);
    let incident_e = select(vec3<f32>(0.0), cross(walk_off, (*s).dir), dot(walk_off, walk_off) > 1e-12);
    return CrystalPlane(frame, axes, wave, (*s).inside_gem, (*s).is_extraordinary, !rc.is_biaxial, incident_e);
}

fn crystal_indices(k: u32, rc: RayConstants) -> vec3<f32> {
    let n_o = HOIST_N_O[k];
    if (rc.is_biaxial) {
        return biaxial_principal_indices(
            material.biaxial_curves.types.z != 0u,
            material.biaxial_curves.types.x,
            material.biaxial_curves.alpha_a,
            material.biaxial_curves.alpha_b,
            material.biaxial_curves.types.y,
            material.biaxial_curves.gamma_a,
            material.biaxial_curves.gamma_b,
            n_o,
            material.dispersion.biaxial_delta_beta_alpha,
            rc.birefringence_delta,
            RAY_LAMBDAS[k],
        );
    }
    var n_e = n_o + rc.birefringence_delta;
    if (EXTRAORDINARY_DISPERSION && material.has_extraordinary_dispersion != 0u) {
        n_e = extraordinary_dispersion_evaluate(material.extraordinary_model_type, material.extraordinary_param_a, material.extraordinary_param_b, RAY_LAMBDAS[k]);
    }
    return vec3<f32>(n_o, n_o, n_e);
}

fn crystal_evaluate(plane: CrystalPlane, indices: vec3<f32>) -> CrystalBoundary {
    return crystal_boundary(
        plane.wave, plane.frame, indices, plane.axes, plane.inside, plane.second,
        plane.ordinary_extraordinary, plane.incident_e,
    );
}

fn crystal_proposals(solution: CrystalBoundary) -> vec3<f32> {
    let available = vec3<f32>(
        select(0.0, 1.0, solution.air.valid && !collect_on), select(0.0, 1.0, solution.first.valid), select(0.0, 1.0, solution.second.valid),
    );
    let count = dot(available, vec3<f32>(1.0));
    if (count == 0.0) {
        return vec3<f32>(0.0);
    }
    let unit = vec4<f32>(1.0, 0.0, 0.0, 0.0);
    let power = max(vec3<f32>(0.0), vec3<f32>(
        crystal_stokes(solution.air, unit, solution.single_input).x,
        crystal_stokes(solution.first, unit, solution.single_input).x,
        crystal_stokes(solution.second, unit, solution.single_input).x,
    )) * available;
    let total = dot(power, vec3<f32>(1.0));
    if (total <= 0.0) {
        return available / count;
    }
    // A channel of exactly zero power is not mixed in while another has power (the CPU twin is
    // `probabilities` in boundary_dispatch.rs).
    let open = available * select(vec3<f32>(0.0), vec3<f32>(1.0), power > vec3<f32>(0.0));
    let open_count = dot(open, vec3<f32>(1.0));
    let mix = R_UNPOL_SELECT_MIN;
    return (1.0 - mix) * (power / total) + (mix / open_count) * open;
}

fn crystal_choose(p: vec3<f32>, draw: f32) -> u32 {
    if (p.x > 0.0 && draw < p.x) {
        return 0u;
    }
    if (p.y > 0.0 && draw < p.x + p.y) {
        return 1u;
    }
    if (p.z > 0.0) {
        return 2u;
    }
    if (p.y > 0.0) {
        return 1u;
    }
    if (p.x > 0.0) {
        return 0u;
    }
    return 3u;
}

fn crystal_channel_at(solution: CrystalBoundary, choice: u32) -> CrystalChannel {
    switch choice {
        case 0u: { return solution.air; }
        case 1u: { return solution.first; }
        default: { return solution.second; }
    }
}

fn crystal_directions_match(channel: CrystalChannel, hero: CrystalChannel, indices: vec3<f32>, hero_indices: vec3<f32>, k: u32) -> bool {
    if (crystal_reference_paths()) {
        return k == 0u || all(bitcast<vec3<u32>>(indices) == bitcast<vec3<u32>>(hero_indices));
    }
    return channel.second == hero.second && channel.is_coherent == hero.is_coherent
        && directions_match(channel.k, hero.k) && directions_match(channel.s, hero.s);
}

fn crystal_leaf_weights() -> mat2x4<f32> {
    var weights = mat2x4<f32>();
    if (collect_on) {
        for (var k = 0u; k < NUM_CHANNELS; k++) {
            weights[k >> 2u][k & 3u] = collect_leaf_weight(RAY_COMPAT[k], 0xFFu);
        }
    }
    return weights;
}

fn crystal_apply_channel(
    h: ptr<function, BounceHit>, incident: vec4<f32>, k: u32,
    draw: CrystalDraw, solution: CrystalBoundary, matched: bool,
) {
    let choice = draw.choice;
    let channel = crystal_channel_at(solution, choice);
    let proposals = crystal_proposals(solution);
    RAY_PATH_PDF[k] *= proposals[choice];
    RAY_STOKES[k] = vec4<f32>(0.0);
    if (!channel.valid) {
        return;
    }
    let outgoing = crystal_stokes(channel, incident, solution.single_input) / draw.probability;
    if (matched) {
        RAY_STOKES[k] = outgoing;
    } else if (crystal_reference_paths()) {
        RAY_PATH_PDF[k] = 0.0;
    } else if (draw.exit_event && outgoing.x > 0.0) {
        (*h).split_mask |= 1u << k;
        HIT_SPLIT_DIR[k] = vec4<f32>(channel.s, outgoing.x);
    }
}

fn narrow_crystal_topology(valid: u32, coherent_bits: u32, second: u32) {
    for (var i = 0u; i < NUM_CHANNELS; i++) {
        let bit = 1u << i;
        if ((valid & bit) != 0u) {
            let coherent_family = select(~coherent_bits, coherent_bits, (coherent_bits & bit) != 0u);
            let mode_family = select(~second, second, (second & bit) != 0u);
            RAY_COMPAT[i] &= (coherent_family & mode_family) | ~valid;
        }
    }
}

fn crystal_apply_channels(
    h: ptr<function, BounceHit>, rc: RayConstants, plane: CrystalPlane,
    draw: CrystalDraw, hero: CrystalBoundary, bounce: u32, hero_indices: vec3<f32>,
) {
    let leaf_weights = crystal_leaf_weights();
    let collect_leaf = collect_on && bounce + 1u < params.max_bounces;
    var scale = 1.0;
    if (!plane.inside) {
        scale = collect_surface_leaf_scale(bounce);
    }
    var mask = 0u;
    var matched_mask = 0u;
    var coherent_mask = 0u;
    var second_mask = 0u;
    for (var k = 0u; k < NUM_CHANNELS; k++) {
        let incident = RAY_STOKES[k];
        var solution = hero;
        var indices = hero_indices;
        if (k != 0u) {
            indices = crystal_indices(k, rc);
            var own_plane = plane;
            if (!all(bitcast<vec3<u32>>(indices) == bitcast<vec3<u32>>(hero_indices))) {
                own_plane.incident_e = vec3<f32>(0.0);
            }
            solution = crystal_evaluate(own_plane, indices);
        }
        crystal_note_lost(k, solution.outcome);
        if (collect_leaf && solution.air.valid) {
            let flux = crystal_stokes(solution.air, incident, solution.single_input);
            collect_stage_leaf(h, k, solution.air.s, flux.x, scale * leaf_weights[k >> 2u][k & 3u]);
        }
        if (draw.choice == 3u) {
            RAY_STOKES[k] = vec4<f32>(0.0);
            continue;
        }
        let channel = crystal_channel_at(solution, draw.choice);
        let matched = channel.valid && crystal_directions_match(channel, draw.channel, indices, hero_indices, k);
        crystal_apply_channel(h, incident, k, draw, solution, matched);
        if (channel.valid) {
            mask |= 1u << k;
            coherent_mask |= select(0u, 1u << k, channel.is_coherent);
            second_mask |= select(0u, 1u << k, channel.second);
            EXIT_DIRS[k] = channel.s;
            CRYSTAL_WAVE_DIRS[k] = channel.k;
        }
        if (matched) {
            matched_mask |= 1u << k;
        }
    }
    if (!crystal_reference_paths() && draw.choice > 0u && draw.choice < 3u) {
        narrow_crystal_topology(mask, coherent_mask, second_mask);
        narrow_compat(mask, matched_mask);
        for (var k = 0u; k < NUM_CHANNELS; k++) {
            EXIT_DIRS[k] = CRYSTAL_WAVE_DIRS[k];
        }
        narrow_compat(mask, matched_mask);
    }
}

fn bounce_arm_crystal(
    s: ptr<function, BounceRay>, h: ptr<function, BounceHit>,
    rc: RayConstants, bounce: u32, seed0: u32,
) -> u32 {
    let plane = crystal_plane(s, h, rc);
    let indices = crystal_indices(0u, rc);
    let hero = crystal_evaluate(plane, indices);
    let proposals = crystal_proposals(hero);
    let choice = crystal_choose(proposals, unit_from_u32(discrete_draw(seed0, bounce, FRESNEL_BRANCH_STREAM)));
    let channel = crystal_channel_at(hero, choice);
    let exit_event = plane.inside && choice == 0u;
    var probability = 0.0;
    if (choice < 3u) {
        probability = proposals[choice];
    }
    // The scalar shadow has no competing density for crystal transmission or split modes.
    (*h).split_mis_weight = 1.0;
    crystal_apply_channels(h, rc, plane, CrystalDraw(choice, channel, probability, exit_event), hero, bounce, indices);
    if (choice == 3u) {
        return PHASE_NEXT;
    }
    (*s).inside_gem = choice != 0u;
    if ((*s).inside_gem) {
        (*s).is_extraordinary = channel.second;
    }
    (*s).origin = (*h).hit_point + channel.s * RAY_EPS;
    (*s).dir = channel.s;
    (*s).k = channel.k;
    return PHASE_NEXT;
}
