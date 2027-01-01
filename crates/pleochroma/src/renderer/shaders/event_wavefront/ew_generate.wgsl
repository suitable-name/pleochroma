@compute @workgroup_size(64)
fn ew_generate(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= ew.chunk_rays) {
        return;
    }

    let gen = transport_generate_ray(i);

    var s: BounceRay = BounceRay();
    s.origin = gen.origin;
    s.dir = gen.dir;
    s.k = gen.dir;
    s.prev_plane_normal = vec3<f32>(0.0, 0.0, 0.0);
    s.pending_light_mis_dir = vec3<f32>(0.0, 0.0, 0.0);
    s.nee_xyz = vec3<f32>(0.0, 0.0, 0.0);
    s.pending_light_mis = 0.0;
    s.inside_gem = false;
    s.is_extraordinary = false;
    s.have_prev_plane_normal = false;
    s.path_escaped = false;
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        RAY_STOKES[k] = vec4<f32>(1.0, 0.0, 0.0, 0.0);
        RAY_RADIANCE[k] = 0.0;
        RAY_PATH_PDF[k] = 1.0;
        RAY_SPLIT_RADIANCE[k] = 0.0;
        RAY_COMPAT[k] = 0xFFu;
    }

    ew_store(i, s);

    ray_core[i].observer = -gen.dir;
    ray_core[i].ray_meta.y = gen.seed0;
    ew_set_tag(i, TAG_EXTEND);
    ray_core[i].ray_meta.w = i;
}
