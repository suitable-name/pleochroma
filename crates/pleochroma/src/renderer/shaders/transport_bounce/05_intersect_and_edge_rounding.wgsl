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
    t_near: f32,
    near_idx: u32,
    near_normal: vec3<f32>,
    t_far: f32,
    far_idx: u32,
    far_normal: vec3<f32>,
) -> HitInfo {
    var result = HitInfo(false, 0.0, vec3<f32>(0.0, 0.0, 0.0), 0u, HIT_SIDE_NONE);
    let n_tools = params.num_tools;
    var st = ct_carve_begin(t_near, t_far);
    // Each scan either settles the answer or moves `pos` past one more tool interval, so
    // `n_tools + 1` scans always suffice.
    for (var scan: u32 = 0u; scan <= n_tools; scan = scan + 1u) {
        if (st.state != CT_STATE_SCAN) {
            break;
        }
        var acc = ct_scan_init();
        for (var k: u32 = 0u; k < n_tools; k = k + 1u) {
            let tool = scene_tool(plane_count, k);
            if (ct_ray_may_hit(tool, origin, dir)) {
                acc = ct_scan_add(acc, k, ct_tool_ray_interval(tool, origin, dir), st.pos);
            }
        }
        st = ct_carve_step(st, acc, t_far);
    }
    if (st.state == CT_STATE_HIT_NEAR) {
        result.hit = true;
        result.t = st.hit_t;
        result.normal = near_normal;
        result.facet_idx = near_idx;
    } else if (st.state == CT_STATE_HIT_FAR) {
        result.hit = true;
        result.t = st.hit_t;
        result.normal = far_normal;
        result.facet_idx = far_idx;
    } else if (st.state == CT_STATE_HIT_TOOL) {
        let tool = scene_tool(plane_count, st.hit_k);
        let point = origin + dir * st.hit_t;
        result.hit = true;
        result.t = st.hit_t;
        result.normal = -ct_tool_outward_normal(tool, point);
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
    return intersect_ray_via(origin, dir, true);
}

// `intersect_ray` reading the planes through `plane_at` (`via_shared`: the kernel filled
// `planes_shared`) or straight from the `planes` binding. Both hold the same values.
fn intersect_ray_via(origin: vec3<f32>, dir: vec3<f32>, via_shared: bool) -> HitInfo {
    var t_near: f32 = -1e30;
    var t_far: f32 = 1e30;
    var near_normal = vec3<f32>(0.0, 0.0, 0.0);
    var far_normal = vec3<f32>(0.0, 0.0, 0.0);
    var near_idx: u32 = 0u;
    var far_idx: u32 = 0u;
    var result = HitInfo(false, 0.0, vec3<f32>(0.0, 0.0, 0.0), 0u, HIT_SIDE_NONE);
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
        let denom = dot(n, dir);
        let side = p.d + dot(n, origin);
        let numer = -side;
        if (abs(denom) > 1e-7) {
            let t = numer / denom;
            if (denom < 0.0) {
                if (t > t_near) {
                    t_near = t;
                    near_normal = n;
                    near_idx = i;
                }
            } else if (t < t_far) {
                t_far = t;
                far_normal = n;
                far_idx = i;
            }
        } else if (side > 0.0) {
            // Ray (near-)parallel to this plane, origin already outside its half-space
            // -- the polyhedron intersection is empty for this ray.
            result.hit = false;
            result.t = 0.0;
            result.normal = vec3<f32>(0.0, 0.0, 0.0);
            result.facet_idx = 0u;
            result.side = HIT_SIDE_NONE;
            return result;
        }
    }
    if (t_near > t_far) {
        result.hit = false;
        result.t = 0.0;
        result.normal = vec3<f32>(0.0, 0.0, 0.0);
        result.facet_idx = 0u;
        result.side = HIT_SIDE_NONE;
    } else if (params.num_tools != 0u) {
        // Concave stone. Planar stones (the default) never take this branch.
        result = intersect_ray_tools(
            origin, dir, num_planes, t_near, near_idx, near_normal, t_far, far_idx, far_normal,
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

// optics::raytracer::transport::inner::bounce_body::miss::interior_exit_hit: the exit facet of an
// interior ray `intersect_ray` reported as a miss (its next facet lies within the `1e-4` restart
// offset). The nearest plane the ray faces, at the smallest distance `t >= 0` along it or at most
// `1e-4` outside it (taken as `t = 0`), is that facet. The caller gates on an interior ray and
// `params.num_tools == 0u`. `hit` is false when no plane lies ahead.
fn interior_exit_hit(origin: vec3<f32>, dir: vec3<f32>) -> HitInfo {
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

// Exit-event split of one channel: optics::raytracer::refraction::try_split_exit_channel.
// Reads the `planes` binding, `params` and `material`, so it stays in the megakernel rather
// than the shared `transport_physics.wgsl` prelude. `split_radiance` is a pointer to the
// caller's local array, like `stokes` and `path_pdf`. The re-entry probe reads the planes from
// the binding, not `planes_shared`: `ew_split_resolve` keeps no shared copy, because the Adreno
// 740 driver does not link it with one.

fn try_split_exit_channel(
    split_radiance: ptr<function, array<f32, 8>>,
    hit_point: vec3<f32>,
    k: u32,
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
) {
    // Exit collection runs only for a stone without tools, on every engine, so a collected leaf
    // cannot re-enter the stone and skips the probe.
    if (!collect_on) {
        let probe = intersect_ray_via(hit_point + dir_k * 1e-4, dir_k, false);
        if (probe.hit) {
            // Bounded re-entry: decline to trace further (a pure energy-loss truncation).
            return;
        }
    }
    let env_spectral = sample_environment_with_rig(dir_k, lambda_k, key_dir, fill_dir, sin_lp, observer);
    (*split_radiance)[k] = fma(max(transmitted_intensity, 0.0) * split_mis_weight, env_spectral, (*split_radiance)[k]);
}

// optics::raytracer::shading_normal_near_edge. Reads the `planes` binding directly, so it
// stays in the megakernel. `shaders/shading_normal.wgsl` holds a standalone copy with its
// own `planes` binding for its Tier 2 self-test.

fn shading_normal_near_edge(hit_point: vec3<f32>, hit_facet_idx: u32, hit_normal: vec3<f32>, rounding_radius: f32) -> vec3<f32> {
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
    return normalize_or_zero(hit_normal * (1.0 - smooth_t) + bisector * smooth_t);
}

// Whether any concave tool contains `p` (`ToolPrimitive::contains`, tools tried in order).
fn scene_any_tool_contains(plane_count: u32, p: vec3<f32>) -> bool {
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
fn shading_normal_for_hit(hit_point: vec3<f32>, hit_facet_idx: u32, hit_normal: vec3<f32>, rounding_radius: f32) -> vec3<f32> {
    if (params.num_tools == 0u || !(rounding_radius > 0.0)) {
        return shading_normal_near_edge(hit_point, hit_facet_idx, hit_normal, rounding_radius);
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
    return shading_normal_near_edge(hit_point, hit_facet_idx, hit_normal, rounding_radius);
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
