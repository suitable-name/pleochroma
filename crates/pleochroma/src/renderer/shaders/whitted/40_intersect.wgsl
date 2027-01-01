struct WtHit { valid: bool, t: f32, normal: vec3<f32>, facet: u32, side: u32 }
fn wt_tool(k: u32) -> CtTool {
    let base = wt.counts.x + k * CT_RECORD_VECS;
    return ct_tool_from_vecs(wt_planes[base], wt_planes[base + 1u], wt_planes[base + 2u],
        wt_planes[base + 3u], wt_planes[base + 4u]);
}
fn wt_intersect(origin: vec3<f32>, dir: vec3<f32>) -> WtHit {
    ct_opaque_init(wt.counts.y);
    var result = WtHit(false, 0.0, vec3<f32>(0.0), 0u, 0u);
    if (wt.counts.x == 0u) { return result; }
    var near = ct_wide(-1e30); var far = ct_wide(1e30);
    var near_n = vec3<f32>(0.0); var far_n = vec3<f32>(0.0);
    var near_i: u32 = 0u; var far_i: u32 = 0u;
    for (var i: u32 = 0u; i < wt.counts.x; i = i + 1u) {
        let plane = wt_planes[i];
        // Plain `dot`, not `fma`: the geometry convention of this intersection.
        let denominator = dot(plane.xyz, dir);
        var side = plane.w + dot(plane.xyz, origin);
        if (wt.counts.y != 0u) {
            side = ct_add(ct_dot(ct_vec(plane.xyz), ct_vec(origin)), ct_wide(plane.w)).x;
        }
        if (abs(denominator) > 1e-7) {
            var t = ct_wide(-side / denominator);
            if (wt.counts.y != 0u) { t = ct_plane_distance(plane.xyz, plane.w, origin, dir); }
            if (denominator < 0.0) {
                if (ct_cmp(t, near) > 0) { near = t; near_n = plane.xyz; near_i = i; }
            } else if (ct_cmp(t, far) < 0) { far = t; far_n = plane.xyz; far_i = i; }
        } else if (side > 0.0) { return result; }
    }
    if (ct_cmp(near, far) > 0) { return result; }
    if (wt.counts.y == 0u) {
        if (near.x > 1e-4) { return WtHit(true, near.x, near_n, near_i, 0u); }
        if (far.x > 1e-4) { return WtHit(true, far.x, far_n, far_i, 0u); }
        return result;
    }
    // At most 128 tools (`GPU_MAX_TOOL_PRIMITIVES`), one bit each in the mask. `ct_ray_may_hit`
    // runs once per tool here; every scan then visits only the tools left in the mask.
    let n_tools = min(wt.counts.y, 128u);
    var mask = ct_mask_empty();
    for (var k: u32 = 0u; k < n_tools; k = k + 1u) {
        if (ct_ray_may_hit(wt_tool(k), origin, dir)) { mask = ct_mask_set(mask, k); }
    }
    var state = ct_carve_begin(near, far);
    let max_scans = ct_mask_count(mask);
    for (var scan: u32 = 0u; scan <= max_scans; scan = scan + 1u) {
        if (state.state != CT_STATE_SCAN) { break; }
        var acc = ct_scan_init();
        for (var w: u32 = 0u; w < 4u; w = w + 1u) {
            var bits = ct_mask_word(mask, w);
            while (bits != 0u) {
                let b = firstTrailingBit(bits);
                bits = bits & (bits - 1u);
                let k = w * 32u + b;
                let iv = ct_tool_ray_interval(wt_tool(k), origin, dir);
                acc = ct_scan_add(acc, k, iv, state.pos);
                // `pos` only grows: a tool at or behind it never covers or follows it again.
                if (!iv.hit || ct_cmp(iv.hi, state.pos) <= 0) { mask = ct_mask_clear(mask, k); }
            }
        }
        state = ct_carve_step(state, acc, far);
    }
    if (state.state == CT_STATE_HIT_NEAR) { result = WtHit(true, state.hit_t.x, near_n, near_i, 0u); }
    if (state.state == CT_STATE_HIT_FAR) { result = WtHit(true, state.hit_t.x, far_n, far_i, 0u); }
    if (state.state == CT_STATE_HIT_TOOL) {
        let normal = -ct_tool_ray_normal(wt_tool(state.hit_k), origin, dir, state.hit_t);
        result = WtHit(true, state.hit_t.x, normal, wt.counts.x + state.hit_k, 0u);
    }
    if (result.valid) { result.side = select(2u, 1u, state.entering); }
    return result;
}
