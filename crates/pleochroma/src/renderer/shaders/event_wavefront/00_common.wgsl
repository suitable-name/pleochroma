// ---------------------------------------------------------------------------------
// Event Wavefront WGSL Common Definitions and Bindings.
//
// Tags, packed buffer structs, bindings (40..43), load/store helpers,
// and workgroup-shared plane cache cooperative fill.
// ---------------------------------------------------------------------------------

const TAG_DONE: u32 = 0u;
const TAG_EXTEND: u32 = 1u;
const TAG_SCATTER: u32 = 2u;
const TAG_SURFACE: u32 = 3u;
const TAG_ARM_BASE: u32 = 3u;
const TAG_SPLIT: u32 = 9u;
const TAG_TAIL: u32 = 10u;
const TAG_FINALIZE: u32 = 11u;
const TAG_NEE_HG: u32 = 12u;     // scatter event parked for ew_nee_hg (HDR environments only)
// The tags below belong to the kernels split off the heavy ones (browser compile time; the last
// two because the Adreno 740 driver does not link the uniaxial arms whole): each is produced only
// when its kernel is in the dispatch list (see `kernels_for`).
const TAG_SCATTER_ORIENTED: u32 = 13u;     // ew_extend -> ew_scatter_oriented (oriented, Bragg)
const TAG_ZONE_ABSORB: u32 = 14u;          // ew_surface -> ew_zoned_absorb (zoned, interior leg)
const TAG_UNI_ENTRY_TRANSMIT: u32 = 15u;   // ew_arm_uni_entry -> ew_arm_uni_entry_transmit
const TAG_UNI_ENTRY_FINISH: u32 = 16u;     // ew_arm_uni_entry_transmit -> ew_arm_uni_entry_finish
const TAG_UNI_INTERNAL_TRANSMIT: u32 = 17u; // ew_arm_uni_internal -> ew_arm_uni_internal_transmit

const RAY_FLAG_INSIDE_GEM: u32 = 1u;
const RAY_FLAG_IS_EXTRAORDINARY: u32 = 2u;
const RAY_FLAG_HAVE_PREV_PLANE_NORMAL: u32 = 4u;
const RAY_FLAG_PATH_ESCAPED: u32 = 8u;

struct EwParams {            // 32 bytes
    chunk_rays: u32,
    bounce: u32,             // round index; equals the megakernel's loop variable
    finalize_all: u32,       // 1 only on the final ew_finalize dispatch
    has_scatter: u32,
    pad0: u32, pad1: u32, pad2: u32, pad3: u32,
}

struct EwRayCore {           // 128 bytes
    origin: vec4<f32>,               // w unused (0)
    dir: vec4<f32>,                  // w unused (0)
    k: vec4<f32>,                    // w unused (0)
    prev_plane_normal: vec4<f32>,    // w unused (0)
    pending_mis_dir: vec4<f32>,      // w = pending_light_mis
    nee_xyz: vec4<f32>,              // w unused (0)
    observer: vec4<f32>,             // w unused (0)
    ray_meta: vec4<u32>,             // x flags, y seed0, z event tag, w tuple (pixel*spp+sample)
}

struct EwRayChan {           // 288 bytes
    stokes: array<vec4<f32>, 8>,
    radiance: array<f32, 8>,
    path_pdf: array<f32, 8>,
    split_radiance: array<f32, 8>,
    lambdas: array<f32, 8>,
    compat: array<u32, 8>,
}

struct EwHit {               // 240 bytes
    hit_point: vec4<f32>,            // w = hit.t
    hit_normal: vec4<f32>,           // w unused (0)
    shading_normal: vec4<f32>,
    wave_dir_at_bounce: vec4<f32>,
    phase_dir_this_check: vec4<f32>, // w = phase_pdf_this_check
    misc: vec4<u32>,                 // x hit.hit (0/1), y pre_bounce_inside_gem, z finish, w arm
    split: vec4<u32>,                // x split_mask, y bits of split_mis_weight, z hit.facet_idx, w 0
    split_dir: array<vec4<f32>, 8>,
}

@group(0) @binding(40) var<uniform> ew: EwParams;
@group(0) @binding(41) var<storage, read_write> ray_core: array<EwRayCore>;
@group(0) @binding(42) var<storage, read_write> ray_chan: array<EwRayChan>;
@group(0) @binding(43) var<storage, read_write> ray_hit: array<EwHit>;

// Hands ray `i` to the kernel of `tag` and marks that kernel as having work in this round or the
// next: the host dispatches a kernel with the count of its flag record, so a kernel no ray waits
// for runs over nothing (`chunk.rs`, `dispatch_chunk_rounds`). Every invocation that sets a flag
// stores the same value.
//
// The flag store is a same-value write race by design: the stored value depends only on the
// uniform `ew` (never on the ray or the tag), so every writer stores identical bits. No atomic is
// used because `ray_meta` is a `vec4<u32>` field and a separate atomic buffer would cost one more
// storage binding against the 8-buffer limit. The host clears the flag records before each
// dispatch (`chunk.rs`, `write_flag_records` and `clear_buffer`).
fn ew_set_tag(i: u32, tag: u32) {
    ray_core[i].ray_meta.z = tag;
    ray_core[ew.chunk_rays + tag].ray_meta.x = (ew.chunk_rays + 63u) / 64u;
}

fn ew_load(i: u32) -> BounceRay {
    var s: BounceRay = BounceRay();
    let core = ray_core[i];
    // The estimator of this ray (exit collection when bit 2 of `params.write_debug_buffers` is
    // set).
    collect_bind(params.write_debug_buffers);
    s.origin = core.origin.xyz;
    s.dir = core.dir.xyz;
    s.k = core.k.xyz;
    s.prev_plane_normal = core.prev_plane_normal.xyz;
    s.pending_light_mis_dir = core.pending_mis_dir.xyz;
    s.pending_light_mis = core.pending_mis_dir.w;
    s.nee_xyz = core.nee_xyz.xyz;
    let flags = core.ray_meta.x;
    s.inside_gem = (flags & RAY_FLAG_INSIDE_GEM) != 0u;
    s.is_extraordinary = (flags & RAY_FLAG_IS_EXTRAORDINARY) != 0u;
    s.have_prev_plane_normal = (flags & RAY_FLAG_HAVE_PREV_PLANE_NORMAL) != 0u;
    s.path_escaped = (flags & RAY_FLAG_PATH_ESCAPED) != 0u;

    let chan = ray_chan[i];
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        s.lambdas[k] = chan.lambdas[k];
        s.stokes[k] = chan.stokes[k];
        s.radiance[k] = chan.radiance[k];
        s.path_pdf[k] = chan.path_pdf[k];
        s.split_radiance[k] = chan.split_radiance[k];
        s.compat[k] = chan.compat[k];
    }
    return s;
}

fn ew_store(i: u32, s: BounceRay) {
    var flags: u32 = 0u;
    if (s.inside_gem) { flags = flags | RAY_FLAG_INSIDE_GEM; }
    if (s.is_extraordinary) { flags = flags | RAY_FLAG_IS_EXTRAORDINARY; }
    if (s.have_prev_plane_normal) { flags = flags | RAY_FLAG_HAVE_PREV_PLANE_NORMAL; }
    if (s.path_escaped) { flags = flags | RAY_FLAG_PATH_ESCAPED; }

    ray_core[i].origin = vec4<f32>(s.origin, 0.0);
    ray_core[i].dir = vec4<f32>(s.dir, 0.0);
    ray_core[i].k = vec4<f32>(s.k, 0.0);
    ray_core[i].prev_plane_normal = vec4<f32>(s.prev_plane_normal, 0.0);
    ray_core[i].pending_mis_dir = vec4<f32>(s.pending_light_mis_dir, s.pending_light_mis);
    ray_core[i].nee_xyz = vec4<f32>(s.nee_xyz, 0.0);
    ray_core[i].ray_meta.x = flags;

    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        ray_chan[i].lambdas[k] = s.lambdas[k];
        ray_chan[i].stokes[k] = s.stokes[k];
        ray_chan[i].radiance[k] = s.radiance[k];
        ray_chan[i].path_pdf[k] = s.path_pdf[k];
        ray_chan[i].split_radiance[k] = s.split_radiance[k];
        ray_chan[i].compat[k] = s.compat[k];
    }
}

fn ew_hit_load(i: u32) -> BounceHit {
    var h = bounce_hit_blank();
    let raw = ray_hit[i];
    h.hit.hit = (raw.misc.x != 0u);
    h.hit.t = raw.hit_point.w;
    h.hit.normal = raw.hit_normal.xyz;
    h.hit.facet_idx = raw.split.z;

    h.hit_point = raw.hit_point.xyz;
    h.shading_normal = raw.shading_normal.xyz;
    h.wave_dir_at_bounce = raw.wave_dir_at_bounce.xyz;
    h.phase_dir_this_check = raw.phase_dir_this_check.xyz;
    h.phase_pdf_this_check = raw.phase_dir_this_check.w;

    h.pre_bounce_inside_gem = (raw.misc.y != 0u);
    h.finish = raw.misc.z;
    h.arm = raw.misc.w;

    h.split_mask = raw.split.x;
    h.split_mis_weight = bitcast<f32>(raw.split.y);
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        h.split_dir[k] = raw.split_dir[k];
    }
    return h;
}

fn ew_hit_store(i: u32, h: BounceHit) {
    ray_hit[i].hit_point = vec4<f32>(h.hit_point, h.hit.t);
    ray_hit[i].hit_normal = vec4<f32>(h.hit.normal, 0.0);
    ray_hit[i].shading_normal = vec4<f32>(h.shading_normal, 0.0);
    ray_hit[i].wave_dir_at_bounce = vec4<f32>(h.wave_dir_at_bounce, 0.0);
    ray_hit[i].phase_dir_this_check = vec4<f32>(h.phase_dir_this_check, h.phase_pdf_this_check);
    ray_hit[i].misc = vec4<u32>(
        select(0u, 1u, h.hit.hit),
        select(0u, 1u, h.pre_bounce_inside_gem),
        h.finish,
        h.arm,
    );
    ray_hit[i].split = vec4<u32>(
        h.split_mask,
        bitcast<u32>(h.split_mis_weight),
        h.hit.facet_idx,
        0u,
    );
    for (var k: u32 = 0u; k < NUM_CHANNELS; k = k + 1u) {
        ray_hit[i].split_dir[k] = h.split_dir[k];
    }
}

// Whether an interior scatter event may be parked for the scattering-point NEE of `ew_nee_hg`.
// The megakernel's `scatter_nee_structure_free`: off in a zoned host with oriented inclusions and
// in a stone with a play-of-color structure (`material.inclusions.header.y`): the shadow ray's
// transmittance has no structure term, while the phase-sampled partner of the light sample is
// delta-tracked through the structure on its next segment.
fn ew_scatter_nee_allowed() -> bool {
    return scatter_nee_structure_free();
}

fn ew_fill_planes_shared(local_index: u32) {
    // The real planes only: with concave tools the `planes` binding also holds
    // `params.num_tools` packed tool records after them (the host packs them with
    // `geometry::tool::pack_planes_and_tools`), which `scene_plane_count` leaves out. The
    // tool records are read straight from storage by `scene_tool`, never via this cache.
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
}
