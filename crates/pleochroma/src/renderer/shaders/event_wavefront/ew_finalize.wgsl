@compute @workgroup_size(64)
fn ew_finalize(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= ew.chunk_rays) {
        return;
    }
    let tag = ray_core[i].ray_meta.z;
    let should_finalize = (tag == TAG_FINALIZE) || (ew.finalize_all != 0u && tag != TAG_DONE);
    if (!should_finalize) {
        return;
    }

    let s = ew_load(i);
    // `ChunkRayBuffers::out_xyz` holds one lost-light word per ray behind the triples.
    CRYSTAL_TAIL_TUPLES = ew.chunk_rays;
    transport_finalize_ray(ray_core[i].ray_meta.w, s.path_escaped, s.nee_xyz);

    ray_core[i].ray_meta.z = TAG_DONE;
}
