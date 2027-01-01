// Arm 5: Generic (isotropic/biaxial/degenerate-uniaxial) bounce.
fn bounce_arm_generic_core(
    s: ptr<function, BounceRay>,
    h: ptr<function, BounceHit>,
    rc: RayConstants,
    bounce: u32,
    seed0: u32,
    observer: vec3<f32>,
) -> u32 {
    let idx = bounce_arm_index(s, h, rc);
    let cos_i = idx.cos_i;
    let n1 = idx.n1;
    let mode = generic_entry_mode(s, h, rc, bounce, seed0);
    // `n2_decision` is the selected mode's index at this interface: `n_o_hero` for the
    // ordinary mode on a uniaxial anisotropic entry, otherwise `n2`. Recomputing the ratio
    // here gives the same bits as the hero-level `sin2_t` when the index is unchanged.
    let n2_decision = select(idx.n2, idx.n_o_hero, mode.entering_anisotropic && !rc.is_biaxial && !mode.use_extraordinary);
    let eta_decision = n1 / n2_decision;
    let cos_t = sqrt(max(1.0 - eta_decision * eta_decision * fma(-cos_i, cos_i, 1.0), 0.0));
    let r_s = fma(n2_decision, -cos_t, n1 * cos_i) / fma(n2_decision, cos_t, n1 * cos_i);
    let r_p = fma(n1, -cos_t, n2_decision * cos_i) / fma(n1, cos_t, n2_decision * cos_i);
    let r_unpol_raw = 0.5 * fma(r_p, r_p, r_s * r_s);
    // Clamped to [0.02, 0.98], a wider range than the per-channel one used for `path_pdf`.
    // This caps the `1/r_unpol` and `1/(1-r_unpol)` divisions below at 50x instead of
    // 10,000x at grazing incidence, which reduces fireflies.
    // A branch is deterministic, and not clamped, only where that is exact for every channel the
    // proposal serves: the hero is past its own critical angle, or its R and every channel's own R
    // are all <= 0 (an index-matched facet always transmits) or all >= 1 (always reflects). A
    // hero that is exactly matched while a dispersive companion is not keeps the clamped
    // proposal (the CPU twin is `scalar_reflect_probability` in refraction/dispatch.rs).
    var r_deterministic = false;
    if (eta_decision * eta_decision * fma(-cos_i, cos_i, 1.0) > 1.0) {
        r_deterministic = true;
    } else if (r_unpol_raw <= 0.0 || r_unpol_raw >= 1.0) {
        let hero_low = r_unpol_raw <= 0.0;
        r_deterministic = true;
        for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
            let n1k = select(1.0, IDX_N_MEDIUM[k], (*s).inside_gem);
            let n2k = select(IDX_N_MEDIUM[k], 1.0, (*s).inside_gem);
            let etak = n1k / n2k;
            let sin2_t_k = etak * etak * fma(-cos_i, cos_i, 1.0);
            var r_k = 1.0;
            if (sin2_t_k <= 1.0) {
                let cos_t_k = sqrt(max(1.0 - sin2_t_k, 0.0));
                let r_s_k = fma(n2k, -cos_t_k, n1k * cos_i) / fma(n2k, cos_t_k, n1k * cos_i);
                let r_p_k = fma(n1k, -cos_t_k, n2k * cos_i) / fma(n1k, cos_t_k, n2k * cos_i);
                r_k = 0.5 * fma(r_p_k, r_p_k, r_s_k * r_s_k);
            }
            r_deterministic = r_deterministic && select(r_k >= 1.0, r_k <= 0.0, hero_low);
        }
    }
    let r_unpol = select(
        clamp(r_unpol_raw, R_UNPOL_SELECT_MIN, R_UNPOL_SELECT_MAX),
        clamp(r_unpol_raw, 0.0, 1.0),
        r_deterministic,
    );
    let rng_bounce = unit_from_u32(discrete_draw(seed0, bounce, FRESNEL_BRANCH_STREAM));
    // Exit collection: no draw. The reflect branch takes the reflection undivided (`r_div` is 1)
    // and the refraction runs undivided (`r_t` is 0). Neither loop changes the densities.
    let collect_entry = collect_on && !(*s).inside_gem;
    let r_div = select(r_unpol, 1.0, collect_on);
    let r_t = select(r_unpol, 0.0, collect_on);
    let run_reflect = collect_on || rng_bounce < r_unpol;

    if (run_reflect) {
        generic_reflect_branch(s, h, rc, idx, bounce, seed0, r_div, collect_entry);
    }
    if (!run_reflect || collect_entry) {
        generic_refract_branch(s, h, rc, idx, mode, r_unpol, r_t);
    }
    return PHASE_NEXT;
}
