// Moves the ray to the scatter point along the sampled direction, then Russian roulette.
fn bounce_scatter_commit(
    s: ptr<function, BounceRay>,
    m: OrientedMedium,
    bounce: u32,
    seed0: u32,
    ev: BounceScatterEvent,
) -> u32 {
    if (material_oriented_active() && ev.bragg == 0u) {
        // (A Bragg reflection's ratio is one: `OrientedScatter::phase_ratio` of the CPU.)
        // Each channel takes the ratio of its own mixture phase to the hero's at the sampled
        // direction. It is applied after the scattering-point NEE, which used the weight without
        // it. `(*s).dir` is still the arrival direction. The NEE piece left the phases of this very
        // event in `ORI_PHASE` when it ran; without it they are evaluated here.
        var hero_phase: f32 = scatter_phases_hero;
        if (!scatter_phases_valid) {
            hero_phase = scatter_phases_evaluate(m, (*s).dir, ev.new_dir);
        }
        scatter_phases_valid = false;
        for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
            var ratio: f32 = 1.0;
            if (hero_phase > 1e-12) {
                ratio = ORI_PHASE[k] / hero_phase;
            }
            RAY_STOKES[k] = RAY_STOKES[k] * ratio;
        }
    }
    (*s).origin = ev.scatter_point;
    (*s).dir = ev.new_dir;
    (*s).k = ev.new_dir;
    (*s).have_prev_plane_normal = false;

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
        for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
            RAY_STOKES[k] = RAY_STOKES[k] * (1.0 / q);
            RAY_SPLIT_RADIANCE[k] = RAY_SPLIT_RADIANCE[k] / q;
        }
    }
    return PHASE_END_STEP;
}

// Scatter phase: interior scatter (HG NEE + RR).
fn bounce_scatter(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    bounce: u32,
    seed0: u32,
    observer: vec3<f32>,
) -> u32 {
    if (bounce_scatter_applies(s)) {
        prepare_scatter_alphas(s, rc);
        // The scatter event's oriented medium, built once for the sample, NEE and commit pieces;
        // plain haze reads nothing.
        var m = OrientedMedium();
        if (material_oriented_active()) {
            m = oriented_medium();
        }
        let ev = bounce_scatter_sample(s, h, rc, m, bounce, seed0);
        if (ev.scattered != 0u) {
            // A stone whose inclusion set has a domain structure (opal, labradorite) takes no
            // scattering-point NEE at any scatter and leaves no MIS carry; a Bragg reflection is
            // one of its events. `ew_scatter_nee_allowed` decides the same.
            if (SCATTER_NEE && params.env_mode == 2u && scatter_nee_structure_free()) {
                bounce_scatter_nee(s, rc, m, bounce, seed0, ev);
            }
            return bounce_scatter_commit(s, m, bounce, seed0, ev);
        }
    }
    return PHASE_NEXT;
}

