// Tier 2 probe of the megakernel's concave-tool path. Not a standalone shader: the host
// (`renderer::gpu::tool_check`) appends it to the generated megakernel source
// (`spectral_transport.generated.wgsl`). It calls the real `intersect_ray`,
// `scene_any_tool_contains` and `shading_normal_for_hit` on the real bindings (`params` = 1,
// `planes` = 3, which hold the planes followed by the packed tool records). It adds two
// bindings of its own (90, 91).
//
// One case per thread; `mode.x` selects the query:
//   0  intersect_ray(origin, dir)            -> a = (hit, t, facet_idx, side), b = (normal, 0)
//                                                   side = HIT_SIDE_* as an exact float
//   1  any tool contains `origin`            -> a = (contained, 0, 0, 0)
//   2  shading_normal_for_hit(origin = hit point, dir = hit normal, facet = mode.y,
//                             rounding radius = origin.w, travel) -> b = (shading normal, 0)
//   8  restart_before_crossed_facet(origin, dir, inside = mode.y == 1, radius = origin.w)
//                                             -> b = (restart origin, 0)
//   3  the plane count the kernel derives           -> a = (scene_plane_count(), arrayLength(&planes), 0, 0)
//   4  interior_exit_hit_tools(origin, dir)  -> a = (hit, t, facet_idx, side), b = (normal, 0)
//   5  interior_exit_hit(origin, dir)        -> a = (hit, t, facet_idx, side), b = (normal, 0)

struct ToolProbeCase {
    origin: vec4<f32>,
    dir: vec4<f32>,
    mode: vec4<u32>,
    travel: vec4<f32>,
}

struct ToolProbeOut {
    a: vec4<f32>,
    b: vec4<f32>,
}

@group(0) @binding(90) var<storage, read> tp_cases: array<ToolProbeCase>;
@group(0) @binding(91) var<storage, read_write> tp_out: array<ToolProbeOut>;

@compute @workgroup_size(64)
fn tool_probe_main(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_index) local_index: u32,
) {
    // The probe calls `ct_tool_ray_interval` and `ct_tool_surface` directly, so it sets the
    // compensated arithmetic's opaque zero itself, as the production queries do.
    ct_opaque_init(params.num_tools);
    // The same plane-cache fill as `transport_main`, before the early return, so that
    // `intersect_ray`'s `plane_at` reads what it reads in production.
    let plane_count = scene_plane_count();
    if (plane_count <= PLANES_SHARED_CAPACITY) {
        var fill_i = local_index;
        loop {
            if (fill_i >= plane_count) {
                break;
            }
            planes_shared[fill_i] = planes[fill_i];
            fill_i = fill_i + 64u;
        }
    }
    workgroupBarrier();

    let idx = gid.x;
    if (idx >= arrayLength(&tp_cases)) {
        return;
    }
    let c = tp_cases[idx];
    var a = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    var b = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    if (c.mode.x == 0u) {
        let h = intersect_ray(c.origin.xyz, c.dir.xyz);
        a = vec4<f32>(select(0.0, 1.0, h.hit), h.t, f32(h.facet_idx), f32(h.side));
        b = vec4<f32>(h.normal, 0.0);
    } else if (c.mode.x == 1u) {
        let inside = scene_any_tool_contains(plane_count, c.origin.xyz);
        a = vec4<f32>(select(0.0, 1.0, inside), 0.0, 0.0, 0.0);
    } else if (c.mode.x == 2u) {
        let n = shading_normal_for_hit(c.origin.xyz, c.mode.y, c.dir.xyz, c.origin.w, c.travel.xyz);
        b = vec4<f32>(n, 0.0);
    } else if (c.mode.x == 8u) {
        let moved = restart_before_crossed_facet(c.origin.xyz, c.dir.xyz, c.mode.y == 1u, c.origin.w);
        b = vec4<f32>(moved, 0.0);
    } else if (c.mode.x == 4u) {
        let h = interior_exit_hit_tools(c.origin.xyz, c.dir.xyz);
        a = vec4<f32>(select(0.0, 1.0, h.hit), h.t, f32(h.facet_idx), f32(h.side));
        b = vec4<f32>(h.normal, 0.0);
    } else if (c.mode.x == 5u) {
        let h = interior_exit_hit(c.origin.xyz, c.dir.xyz);
        a = vec4<f32>(select(0.0, 1.0, h.hit), h.t, f32(h.facet_idx), f32(h.side));
        b = vec4<f32>(h.normal, 0.0);
    } else if (c.mode.x == 6u) {
        let cutter = scene_tool(plane_count, c.mode.y);
        if (ct_ray_may_hit(cutter, c.origin.xyz, c.dir.xyz)) {
            let iv = ct_tool_ray_interval(cutter, c.origin.xyz, c.dir.xyz);
            a = vec4<f32>(select(0.0, 1.0, iv.hit), iv.lo.x, iv.hi.x, 0.0);
            b = vec4<f32>(iv.lo.y, iv.hi.y, 0.0, 0.0);
        }
    } else if (c.mode.x == 7u) {
        let sd = ct_tool_surface(scene_tool(plane_count, c.mode.y), c.origin.xyz);
        a = vec4<f32>(1.0, sd.sd, 0.0, 0.0);
        b = vec4<f32>(sd.n, 0.0);
    } else {
        a = vec4<f32>(f32(plane_count), f32(arrayLength(&planes)), 0.0, 0.0);
    }
    tp_out[idx] = ToolProbeOut(a, b);
}
