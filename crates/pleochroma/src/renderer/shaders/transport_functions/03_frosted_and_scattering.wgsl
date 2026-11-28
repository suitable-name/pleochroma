// ---------------------------------------------------------------------------------
// Inclusion scattering: optics::raytracer::{henyey_greenstein_phase,
// sample_henyey_greenstein_direction, maybe_scatter_or_extinguish}. Calls the same
// `transport_physics.wgsl` functions the megakernel uses for scattering materials.
// ---------------------------------------------------------------------------------

struct HgPhaseCase {
    cos_theta: f32,
    g: f32,
    _pad0: f32,
    _pad1: f32,
}

@group(0) @binding(30) var<storage, read> hg_phase_cases: array<HgPhaseCase>;
@group(0) @binding(31) var<storage, read_write> hg_phase_out: array<f32>;

@compute @workgroup_size(64)
fn hg_phase_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= arrayLength(&hg_phase_cases)) {
        return;
    }
    let c = hg_phase_cases[idx];
    hg_phase_out[idx] = henyey_greenstein_phase(c.cos_theta, c.g);
}

struct HgSampleCase {
    u1: f32,
    u2: f32,
    g: f32,
    _pad0: f32,
    forward: vec3<f32>,
    _pad1: f32,
}

@group(0) @binding(32) var<storage, read> hg_sample_cases: array<HgSampleCase>;
@group(0) @binding(33) var<storage, read_write> hg_sample_out: array<f32>;

@compute @workgroup_size(64)
fn hg_sample_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= arrayLength(&hg_sample_cases)) {
        return;
    }
    let c = hg_sample_cases[idx];
    let dir = sample_henyey_greenstein_direction(c.u1, c.u2, c.g, c.forward);
    hg_sample_out[idx * 3u + 0u] = dir.x;
    hg_sample_out[idx * 3u + 1u] = dir.y;
    hg_sample_out[idx * 3u + 2u] = dir.z;
}

