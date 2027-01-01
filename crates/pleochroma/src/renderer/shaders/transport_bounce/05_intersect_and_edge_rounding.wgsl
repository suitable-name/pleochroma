// optics::raytracer::intersect_polyhedron

// `HitInfo::side`: direction the ray crossed the hit surface. `NONE` for a stone without
// tools, where the bounce's inside/outside toggle is exact. With tools, `ENTRY` means the
// ray before the hit is in air or a cavity, `EXIT` means it is in the material. Twin of the
// `Option<bool>` returned by `intersect_stone_soa_side`.
const HIT_SIDE_NONE: u32 = 0u;
const HIT_SIDE_ENTRY: u32 = 1u;
const HIT_SIDE_EXIT: u32 = 2u;

struct HitInfo {
    hit: bool,
    t: f32,
    normal: vec3<f32>,
    // `optics::raytracer::HitRecord::facet_idx`, used to index `facet_finishes`. Matches the
    // `.unwrap_or(0)` fallback of `near_facet`/`far_facet`: `0u` when there is no hit.
    facet_idx: u32,
    // `HIT_SIDE_*`, see above.
    side: u32,
}

// optics::raytracer::intersect_stone::carve, for a stone with concave tools (`params.num_tools
// > 0`): the first change of the "inside the stone" state past `1e-4` along the ray, where
// the stone is the slab `[a, b]` of the planes minus the tool intervals. The slab (`a`/`b`
// and the planes that bound them) comes from `intersect_ray`'s own plane loop. The scan
// logic is the shared, pure `ct_*` code (`transport_physics/10_concave_tools.wgsl`); this
// function only fetches the tool records. A tool hit has facet id `plane_count + k` and the
// stone's outward normal, which is the negated tool normal.
fn intersect_ray_tools(
    origin: vec3<f32>,
    dir: vec3<f32>,
    plane_count: u32,
    t_near: CtWide,
    near_idx: u32,
    near_normal: vec3<f32>,
    t_far: CtWide,
    far_idx: u32,
    far_normal: vec3<f32>,
) -> HitInfo {
    var result = HitInfo(false, 0.0, vec3<f32>(0.0, 0.0, 0.0), 0u, HIT_SIDE_NONE);
    // At most 128 tools (`GPU_MAX_TOOL_PRIMITIVES`), one bit each in the mask.
    let n_tools = min(params.num_tools, 128u);
    // The tools whose bounding sphere the ray touches: the only place `ct_ray_may_hit` runs.
    var mask = ct_mask_empty();
    for (var k: u32 = 0u; k < n_tools; k = k + 1u) {
        if (ct_ray_may_hit(scene_tool(plane_count, k), origin, dir)) {
            mask = ct_mask_set(mask, k);
        }
    }
    var st = ct_carve_begin(t_near, t_far);
    // Each scan either settles the answer or moves `pos` past one more tool interval, so one
    // scan more than the tools in the mask always suffices.
    let max_scans = ct_mask_count(mask);
    for (var scan: u32 = 0u; scan <= max_scans; scan = scan + 1u) {
        if (st.state != CT_STATE_SCAN) {
            break;
        }
        var acc = ct_scan_init();
        for (var w: u32 = 0u; w < 4u; w = w + 1u) {
            var bits = ct_mask_word(mask, w);
            while (bits != 0u) {
                let b = firstTrailingBit(bits);
                bits = bits & (bits - 1u);
                let k = w * 32u + b;
                let tool = scene_tool(plane_count, k);
                let iv = ct_tool_ray_interval(tool, origin, dir);
                acc = ct_scan_add(acc, k, iv, st.pos);
                // `pos` only grows: a tool at or behind it never covers or follows it again.
                if (!iv.hit || ct_cmp(iv.hi, st.pos) <= 0) {
                    mask = ct_mask_clear(mask, k);
                }
            }
        }
        st = ct_carve_step(st, acc, t_far);
    }
    if (st.state == CT_STATE_HIT_NEAR) {
        result.hit = true;
        result.t = st.hit_t.x;
        result.normal = near_normal;
        result.facet_idx = near_idx;
    } else if (st.state == CT_STATE_HIT_FAR) {
        result.hit = true;
        result.t = st.hit_t.x;
        result.normal = far_normal;
        result.facet_idx = far_idx;
    } else if (st.state == CT_STATE_HIT_TOOL) {
        let tool = scene_tool(plane_count, st.hit_k);
        result.hit = true;
        result.t = st.hit_t.x;
        result.normal = -ct_tool_ray_normal(tool, origin, dir, st.hit_t);
        result.facet_idx = plane_count + st.hit_k;
    }
    // The carve's own entry/exit (`CtCarve::entering`), for every kind of hit.
    if (result.hit) {
        if (st.entering) {
            result.side = HIT_SIDE_ENTRY;
        } else {
            result.side = HIT_SIDE_EXIT;
        }
    }
    return result;
}

fn intersect_ray(origin: vec3<f32>, dir: vec3<f32>) -> HitInfo {
    ct_opaque_init(params.num_tools);
    return intersect_ray_via(origin, dir, true);
}

// `intersect_ray` reading the planes through `plane_at` (`via_shared`: the kernel filled
// `planes_shared`) or straight from the `planes` binding. Both hold the same values.
fn intersect_ray_via(origin: vec3<f32>, dir: vec3<f32>, via_shared: bool) -> HitInfo {
    let slab = polyhedron_slab(origin, dir, via_shared);
    let t_near = slab.t_near;
    let t_far = slab.t_far;
    let near_normal = slab.near_normal;
    let far_normal = slab.far_normal;
    let near_idx = slab.near_idx;
    let far_idx = slab.far_idx;
    let num_planes = scene_plane_count();
    var result = HitInfo(false, 0.0, vec3<f32>(0.0, 0.0, 0.0), 0u, HIT_SIDE_NONE);
    if (slab.empty) {
        return result;
    }
    if (ct_cmp(slab.near_wide, slab.far_wide) > 0) {
        result.hit = false;
        result.t = 0.0;
        result.normal = vec3<f32>(0.0, 0.0, 0.0);
        result.facet_idx = 0u;
        result.side = HIT_SIDE_NONE;
    } else if (params.num_tools != 0u) {
        // Concave stone. Planar stones (the default) never take this branch.
        result = intersect_ray_tools(
            origin, dir, num_planes, slab.near_wide, near_idx, near_normal,
            slab.far_wide, far_idx, far_normal,
        );
    } else if (t_near > 1e-4) {
        result.hit = true;
        result.t = t_near;
        result.normal = near_normal;
        result.facet_idx = near_idx;
        result.side = HIT_SIDE_NONE;
    } else if (t_far > 1e-4) {
        result.hit = true;
        result.t = t_far;
        result.normal = far_normal;
        result.facet_idx = far_idx;
        result.side = HIT_SIDE_NONE;
    } else {
        result.hit = false;
        result.t = 0.0;
        result.normal = vec3<f32>(0.0, 0.0, 0.0);
        result.facet_idx = 0u;
        result.side = HIT_SIDE_NONE;
    }
    return result;
}

// The polyhedron's slab along a ray: the plane loop of `intersect_ray_via`. `empty` is set when
// the ray runs (near-)parallel to a plane and starts outside its half-space, so the polyhedron
// intersection is empty.
struct PolySlab {
    empty: bool,
    t_near: f32,
    t_far: f32,
    near_normal: vec3<f32>,
    far_normal: vec3<f32>,
    near_idx: u32,
    far_idx: u32,
    near_wide: CtWide,
    far_wide: CtWide,
}

fn polyhedron_slab(origin: vec3<f32>, dir: vec3<f32>, via_shared: bool) -> PolySlab {
    var t_near: f32 = -1e30;
    var t_far: f32 = 1e30;
    var near_normal = vec3<f32>(0.0, 0.0, 0.0);
    var far_normal = vec3<f32>(0.0, 0.0, 0.0);
    var near_idx: u32 = 0u;
    var near_wide = ct_wide(-1e30);
    var far_wide = ct_wide(1e30);
    var far_idx: u32 = 0u;
    // The real planes only: with tools, `planes` also holds their records.
    let num_planes = scene_plane_count();
    for (var i: u32 = 0u; i < num_planes; i = i + 1u) {
        var p = FacetPlane(vec3<f32>(0.0, 0.0, 0.0), 0.0);
        if (via_shared) {
            p = plane_at(i, num_planes);
        } else {
            p = planes[i];
        }
        let n = p.normal;
        var denom = dot(n, dir);
        var side = p.d + dot(n, origin);
        if (params.num_tools != 0u) {
            let normal = ct_vec(n);
            denom = ct_dot(normal, ct_vec(dir)).x;
            side = ct_add(ct_dot(normal, ct_vec(origin)), ct_wide(p.d)).x;
        }
        let numer = -side;
        if (abs(denom) > 1e-7) {
            let t = numer / denom;
            var wide = ct_wide(t);
            if (params.num_tools != 0u) { wide = ct_plane_distance(n, p.d, origin, dir); }
            if (denom < 0.0) {
                if (ct_cmp(wide, near_wide) > 0) {
                    near_wide = wide;
                    t_near = wide.x;
                    near_normal = n;
                    near_idx = i;
                }
            } else if (ct_cmp(wide, far_wide) < 0) {
                far_wide = wide;
                t_far = wide.x;
                far_normal = n;
                far_idx = i;
            }
        } else if (side > 0.0) {
            // Ray (near-)parallel to this plane, origin already outside its half-space
            // -- the polyhedron intersection is empty for this ray.
            return PolySlab(true, t_near, t_far, near_normal, far_normal, near_idx, far_idx, near_wide, far_wide);
        }
    }
    return PolySlab(false, t_near, t_far, near_normal, far_normal, near_idx, far_idx, near_wide, far_wide);
}

// optics::raytracer::transport::inner::bounce_body::miss::interior_exit_hit: the exit facet of an
// interior ray `intersect_ray` reported as a miss (its next facet lies within the `1e-4` restart
// offset). The nearest plane the ray faces, at the smallest distance `t >= 0` along it or at most
// `1e-4` outside it (taken as `t = 0`), is that facet. The caller gates on an interior ray and
// `params.num_tools == 0u` (a stone with tools uses `interior_exit_hit_tools`). `hit` is false
// when no plane lies ahead.
fn interior_exit_hit(origin: vec3<f32>, dir: vec3<f32>) -> HitInfo {
    ct_opaque_init(params.num_tools);
    var result = HitInfo(false, 0.0, vec3<f32>(0.0, 0.0, 0.0), 0u, HIT_SIDE_NONE);
    let num_planes = scene_plane_count();
    for (var i: u32 = 0u; i < num_planes; i = i + 1u) {
        let p = plane_at(i, num_planes);
        let denom = dot(p.normal, dir);
        if (denom <= 1e-7) {
            continue;
        }
        let t_raw = -(p.d + dot(p.normal, origin)) / denom;
        if (t_raw < -1e-4) {
            continue;
        }
        let t = max(t_raw, 0.0);
        if (!result.hit || t < result.t) {
            result.hit = true;
            result.t = t;
            result.normal = p.normal;
            result.facet_idx = i;
        }
    }
    return result;
}

// optics::raytracer::intersect_stone::lost_interior_exit: the exit of an interior ray of a stone
// with tools (`params.num_tools > 0u`) that `intersect_ray` reported as a miss. The stone along
// the ray is the slab minus the tool intervals; the ray leaves through the end of the last
// stretch of material at or before `1e-4`, at `t = max(end, 0)` (far facet, or the tool whose
// interval starts there, with facet id `plane_count + k` and the negated tool normal). `hit` is
// false when the ray is not in the material; the caller then clears `inside_gem`. The side is
// `HIT_SIDE_EXIT` for a hit.
fn interior_exit_hit_tools(origin: vec3<f32>, dir: vec3<f32>) -> HitInfo {
    ct_opaque_init(params.num_tools);
    var result = HitInfo(false, 0.0, vec3<f32>(0.0, 0.0, 0.0), 0u, HIT_SIDE_NONE);
    let slab = polyhedron_slab(origin, dir, true);
    if (slab.empty || ct_cmp(slab.near_wide, slab.far_wide) >= 0) {
        return result;
    }
    let num_planes = scene_plane_count();
    // At most 128 tools (`GPU_MAX_TOOL_PRIMITIVES`), one bit each in the mask.
    let n_tools = min(params.num_tools, 128u);
    // The tools whose bounding sphere the ray touches: the only place `ct_ray_may_hit` runs.
    var mask = ct_mask_empty();
    for (var k: u32 = 0u; k < n_tools; k = k + 1u) {
        if (ct_ray_may_hit(scene_tool(num_planes, k), origin, dir)) {
            mask = ct_mask_set(mask, k);
        }
    }
    var e = ct_exit_begin(slab.far_wide);
    // Each scan either settles the walk or moves it back past one more tool interval, so one
    // scan more than the tools in the mask always suffices.
    let max_scans = ct_mask_count(mask);
    for (var scan: u32 = 0u; scan <= max_scans; scan = scan + 1u) {
        if (e.settled) {
            break;
        }
        var acc = ct_exit_scan_init();
        for (var w: u32 = 0u; w < 4u; w = w + 1u) {
            var bits = ct_mask_word(mask, w);
            while (bits != 0u) {
                let b = firstTrailingBit(bits);
                bits = bits & (bits - 1u);
                let k = w * 32u + b;
                let iv = ct_tool_ray_interval(scene_tool(num_planes, k), origin, dir);
                acc = ct_exit_scan_add(acc, k, iv, e);
                // `pos` only shrinks: a tool that is missed or starts at or after it never
                // covers it again.
                if (!iv.hit || ct_cmp(iv.lo, e.pos) > 0) {
                    mask = ct_mask_clear(mask, k);
                }
            }
        }
        e = ct_exit_step(e, acc);
    }
    if (!ct_exit_found(e, slab.near_wide)) {
        return result;
    }
    result.hit = true;
    result.t = max(e.pos.x, 0.0);
    result.side = HIT_SIDE_EXIT;
    if (e.kind == 1u) {
        result.normal = slab.far_normal;
        result.facet_idx = slab.far_idx;
    } else {
        let tool = scene_tool(num_planes, e.k);
        result.normal = -ct_tool_ray_normal(tool, origin, dir, e.pos);
        result.facet_idx = num_planes + e.k;
    }
    return result;
}

// Exit-event split of one channel: optics::raytracer::refraction::try_split_exit_channel.
// Reads the `planes` binding, `params` and `material`, so it stays in the megakernel rather
// than the shared `transport_physics.wgsl` prelude. It takes the channel's `split_radiance` value and
// returns the new one (the caller stores it at its own loop index, array rule (c)). The re-entry probe reads the planes from
// the binding, not `planes_shared`: `ew_split_resolve` keeps no shared copy, because the Adreno
// 740 driver does not link it with one.

fn try_split_exit_channel(
    split_radiance_k: f32,
    hit_point: vec3<f32>,
    lambda_k: f32,
    dir_k: vec3<f32>,
    transmitted_intensity: f32,
    key_dir: vec3<f32>,
    fill_dir: vec3<f32>,
    sin_lp: f32,
    observer: vec3<f32>,
    // `ExitSplitCtx::split_mis_weight`: balance-heuristic weight against a live NEE carry
    // from the scatter event that led into this bounce, `1.0` when there is none. Set once
    // per bounce by the caller.
    split_mis_weight: f32,
) -> f32 {
    // Exit collection runs only for a stone without tools, on every engine, so a collected leaf
    // cannot re-enter the stone and skips the probe.
    // Past the hull for a direction that runs behind the sharp facet of a rounded edge; the
    // tray lookup of a tray variant starts here too.
    var leaf_start = hit_point + dir_k * 1e-4;
    if (material.edge_rounding_radius > 0.0) {
        leaf_start = leaving_origin(hit_point, dir_k);
    }
    if (!collect_on) {
        let probe = intersect_ray_via(leaf_start, dir_k, false);
        if (probe.hit) {
            // Bounded re-entry: decline to trace further (a pure energy-loss truncation).
            return split_radiance_k;
        }
    }
    let env_spectral = sample_environment_with_rig(dir_k, lambda_k, key_dir, fill_dir, sin_lp, observer);
    // The light technique's weight applies to the light-sampled radiance of this channel's
    // own direction only.
    let mis = nee_effective_light_mis(split_mis_weight, dir_k, key_dir, observer);
    return fma(max(transmitted_intensity, 0.0) * mis, env_spectral, split_radiance_k);
}

// optics::raytracer::shading_normal_near_edge. Reads the `planes` binding directly, so it
// stays in the megakernel. `shaders/shading_normal.wgsl` holds a standalone copy with its
// own `planes` binding for its Tier 2 self-test.

fn shading_normal_near_edge(hit_point: vec3<f32>, hit_facet_idx: u32, hit_normal: vec3<f32>, rounding_radius: f32, travel: vec3<f32>) -> vec3<f32> {
    if (!(rounding_radius > 0.0)) {
        return hit_normal;
    }
    var nearest_dist: f32 = 1e30;
    var nearest_normal = hit_normal;
    let num_planes = scene_plane_count();
    for (var i: u32 = 0u; i < num_planes; i = i + 1u) {
        if (i == hit_facet_idx) {
            continue;
        }
        let p = planes[i];
        let dist = -(p.d + dot(p.normal, hit_point));
        if (dist < nearest_dist) {
            nearest_dist = dist;
            nearest_normal = p.normal;
        }
    }
    if (nearest_dist >= rounding_radius) {
        return hit_normal;
    }
    let t = clamp(1.0 - nearest_dist / rounding_radius, 0.0, 1.0);
    let smooth_t = t * t * fma(-2.0, t, 3.0);
    let bisector = normalize_or_zero(hit_normal + nearest_normal);
    let rounded = normalize_or_zero(hit_normal * (1.0 - smooth_t) + bisector * smooth_t);
    // `normal_faces_ray`: a bent normal the arriving ray does not face is not used.
    if (dot(travel, rounded) * dot(travel, hit_normal) > 0.0) {
        return rounded;
    }
    return hit_normal;
}

const RESTART_ON_FACET: f32 = 4e-6;
const RESTART_CROSSING_COSINE: f32 = 1e-3;

// optics::raytracer::intersect::hull_exit_start: where a ray that left the surface point `point`
// along `dir` leaves the convex hull of the planes, when it went from that point into the hull
// (a rounded edge is convex, so such a ray has left the stone for good). `w` is 1 then; else `w`
// is 0 and `xyz` is `point` plus the restart offset. Reads the `planes` binding itself:
// `ew_split_resolve` keeps no shared copy.
fn hull_exit_start(point: vec3<f32>, dir: vec3<f32>) -> vec4<f32> {
    let start = point + RAY_EPS * dir;
    var on_surface = false;
    var exit: f32 = 1e30;
    let num_planes = scene_plane_count();
    for (var i: u32 = 0u; i < num_planes; i = i + 1u) {
        let p = planes[i];
        let here = p.d + dot(p.normal, point);
        if (here > RESTART_ON_FACET || p.d + dot(p.normal, start) >= 0.0) {
            return vec4<f32>(start, 0.0);
        }
        on_surface = on_surface || here >= -RESTART_ON_FACET;
        let along = dot(p.normal, dir);
        if (along > 1e-7) {
            exit = min(exit, -here / along);
        }
    }
    if (!(on_surface && exit < 1e30)) {
        return vec4<f32>(start, 0.0);
    }
    return vec4<f32>(point + (max(exit, 0.0) + RAY_EPS) * dir, 1.0);
}

// optics::raytracer::intersect::leaving_origin: the start of a ray that leaves `point` outwards
// (an exit leaf, a shadow ray).
fn leaving_origin(point: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    return hull_exit_start(point, dir).xyz;
}

// optics::raytracer::intersect::restart_before_crossed_facet: the restart of a ray whose
// direction crosses the facet it left against its medium, as a bent normal can send it. Inside:
// the facet is met again (set back, or on the facet where that would leave the stone). Outside:
// gone for good, past the hull. The CPU is handed the facet; no phase here carries its index
// to the next extend, so it is the plane the point left lies on, and the set back is taken only
// when it stays on the inner side of every plane.
fn restart_before_crossed_facet(origin: vec3<f32>, dir: vec3<f32>, inside: bool, rounding_radius: f32) -> vec3<f32> {
    if (!(rounding_radius > 0.0)) {
        return origin;
    }
    let left = origin - RAY_EPS * dir;
    let back = origin - 3.0 * RAY_EPS * dir;
    var crossed = false;
    var back_stays = true;
    let num_planes = scene_plane_count();
    for (var i: u32 = 0u; i < num_planes; i = i + 1u) {
        let p = plane_at(i, num_planes);
        let here = p.d + dot(p.normal, left);
        if (here > RESTART_ON_FACET) {
            return origin;
        }
        let along = dot(p.normal, dir);
        if (here >= -RESTART_ON_FACET) {
            if ((inside && along > RESTART_CROSSING_COSINE) || (!inside && along < 0.0)) {
                crossed = true;
            }
        }
        back_stays = back_stays && p.d + dot(p.normal, back) <= 0.0;
    }
    if (!crossed) {
        return origin;
    }
    if (inside) {
        if (back_stays) {
            return back;
        }
        return left;
    }
    let moved = hull_exit_start(left, dir);
    if (moved.w > 0.5) {
        return moved.xyz;
    }
    return origin;
}

// Whether any concave tool contains `p` (`ToolPrimitive::contains`, tools tried in order).
fn scene_any_tool_contains(plane_count: u32, p: vec3<f32>) -> bool {
    ct_opaque_init(params.num_tools);
    let n_tools = params.num_tools;
    for (var k: u32 = 0u; k < n_tools; k = k + 1u) {
        let tool = scene_tool(plane_count, k);
        if (ct_point_may_be_inside(tool, p) && ct_tool_contains(tool, p)) {
            return true;
        }
    }
    return false;
}

// optics::raytracer::transport::inner::shading_normal_for_hit: the edge-rounded shading
// normal of a hit on a (possibly concave) stone. A planar stone, or no rounding, gives
// `shading_normal_near_edge` unchanged. With tools, rounding is skipped for a hit on a tool
// surface, and for a plane hit within `rounding_radius` of a tool, because the blend would
// pick the wrong neighbour. Tool proximity is tested at four in-plane points one radius away.
fn shading_normal_for_hit(hit_point: vec3<f32>, hit_facet_idx: u32, hit_normal: vec3<f32>, rounding_radius: f32, travel: vec3<f32>) -> vec3<f32> {
    if (params.num_tools == 0u || !(rounding_radius > 0.0)) {
        return shading_normal_near_edge(hit_point, hit_facet_idx, hit_normal, rounding_radius, travel);
    }
    let plane_count = scene_plane_count();
    if (hit_facet_idx >= plane_count) {
        return hit_normal;
    }
    let basis = frosted_orthonormal_basis(hit_normal);
    if (scene_any_tool_contains(plane_count, hit_point + basis.t * rounding_radius)
        || scene_any_tool_contains(plane_count, hit_point + (-basis.t) * rounding_radius)
        || scene_any_tool_contains(plane_count, hit_point + basis.b * rounding_radius)
        || scene_any_tool_contains(plane_count, hit_point + (-basis.b) * rounding_radius)) {
        return hit_normal;
    }
    return shading_normal_near_edge(hit_point, hit_facet_idx, hit_normal, rounding_radius, travel);
}

// The smallest sine of the angle between two facet normals that `surface_along_facet_distance`
// divides by (`MIN_EDGE_SIN` of `surface/edge.rs`).
const SURF_MIN_EDGE_SIN: f32 = 1e-3;

// optics::raytracer::surface::edge::along_facet_distance: the distance from `point` on the facet
// with normal `own` to the line where that facet meets plane `p`, measured along the facet: the
// signed distance to `p`, negated as in `shading_normal_near_edge`, divided by the sine of the
// angle between the two normals. `has_own` is false when `facet_idx` names no plane: the plain
// plane distance.
fn surface_along_facet_distance(own: vec3<f32>, has_own: bool, p: FacetPlane, point: vec3<f32>) -> f32 {
    let to_plane = -(p.d + dot(p.normal, point));
    if (!has_own) {
        return to_plane;
    }
    let cos_n = dot(own, p.normal);
    let sin_n = max(sqrt(max(fma(cos_n, -cos_n, 1.0), 0.0)), SURF_MIN_EDGE_SIN);
    return to_plane / sin_n;
}

// optics::raytracer::surface::edge::in_edge_band: whether `point` on facet `facet_idx` lies
// within `width` of another facet's edge, measured along the facet, that is, in the band along
// an edge. The signed distance is negated so that it is zero at a shared edge and positive inside
// the stone (the convention of `shading_normal_near_edge`). Planar stones only: the caller gates
// on `params.num_tools == 0u`.
fn surface_in_edge_band(point: vec3<f32>, facet_idx: u32, width: f32) -> bool {
    let num_planes = scene_plane_count();
    let has_own = facet_idx < num_planes;
    var own = vec3<f32>(0.0, 0.0, 0.0);
    if (has_own) {
        own = plane_at(facet_idx, num_planes).normal;
    }
    for (var i: u32 = 0u; i < num_planes; i = i + 1u) {
        if (i != facet_idx) {
            let p = plane_at(i, num_planes);
            if (surface_along_facet_distance(own, has_own, p, point) < width) {
                return true;
            }
        }
    }
    return false;
}

// optics::raytracer::surface::edge::edge_distance: the distance of `point` on facet
// `facet_idx` to the nearest OTHER facet's edge, measured along the facet (a huge value for a
// stone with one plane).
fn surface_edge_distance(point: vec3<f32>, facet_idx: u32) -> f32 {
    var nearest: f32 = 1e30;
    let num_planes = scene_plane_count();
    let has_own = facet_idx < num_planes;
    var own = vec3<f32>(0.0, 0.0, 0.0);
    if (has_own) {
        own = plane_at(facet_idx, num_planes).normal;
    }
    for (var i: u32 = 0u; i < num_planes; i = i + 1u) {
        if (i != facet_idx) {
            let p = plane_at(i, num_planes);
            nearest = min(nearest, surface_along_facet_distance(own, has_own, p, point));
        }
    }
    return nearest;
}
