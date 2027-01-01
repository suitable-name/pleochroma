// GPU struct-layout self-test kernel, driven by
// `renderer::gpu::layout_check::run_transport_params`. Not a physics kernel.
//
// Echoes every field of `GpuTransportParams` to an output buffer, so `layout_check` can compare
// raw bytes (padding included) against the `#[repr(C)]` offsets in `renderer::buffers`.
// Same mechanism as `layout_echo.wgsl` and `phase1_layout_echo.wgsl`.
//
// `build.rs` prepends the declarations: `GpuTransportParams` from
// `transport_bounce/02_scene_bindings.wgsl`, `GpuReduceParams` from `reduce_xyz.wgsl`,
// `GpuWavefrontParams` (`WavefrontParams` there) from `wavefront_transport.wgsl`, and
// `GpuHdrEnvDims` (`HdrEnvDims` there) and `GpuDistDims` from
// `transport_physics/05_nee_env_sampling.wgsl`.

@group(0) @binding(0) var<storage, read> in_params: GpuTransportParams;
@group(0) @binding(1) var<storage, read_write> out_params: GpuTransportParams;

@compute @workgroup_size(1)
fn echo_transport_params() {
    out_params.num_pixels = in_params.num_pixels;
    out_params.max_bounces = in_params.max_bounces;
    out_params.sample_offset = in_params.sample_offset;
    out_params.env_mode = in_params.env_mode;
    out_params.l0 = in_params.l0;
    out_params.studio_temp_k = in_params.studio_temp_k;
    out_params.studio_spot_mult = in_params.studio_spot_mult;
    out_params.studio_exposure = in_params.studio_exposure;
    out_params.studio_light_yaw = in_params.studio_light_yaw;
    out_params.studio_light_pitch = in_params.studio_light_pitch;
    out_params.pixel_offset = in_params.pixel_offset;
    out_params.write_debug_buffers = in_params.write_debug_buffers;
    out_params.white_balance = in_params.white_balance;
    out_params.studio_use_d65 = in_params.studio_use_d65;
    out_params.studio_model = in_params.studio_model;
    out_params.backdrop = in_params.backdrop;
    out_params.surface_glare = in_params.surface_glare;
    out_params.head_shadow_outer_cos = in_params.head_shadow_outer_cos;
    out_params.head_shadow_inner_cos = in_params.head_shadow_inner_cos;
    out_params.tent_flat = in_params.tent_flat;
    out_params.num_tools = in_params.num_tools;
    out_params.hdr_exposure = in_params.hdr_exposure;
    out_params.tent_walls = in_params.tent_walls;
    out_params.tent_cards = in_params.tent_cards;
    out_params.tent_spark = in_params.tent_spark;
    out_params.tent_ground = in_params.tent_ground;
    out_params.hdr_rot_cos = in_params.hdr_rot_cos;
    out_params.hdr_rot_sin = in_params.hdr_rot_sin;
    out_params._pad_hdr_rot0 = in_params._pad_hdr_rot0;
    out_params._pad_hdr_rot1 = in_params._pad_hdr_rot1;
    out_params.sky_axis = in_params.sky_axis;
}

// `renderer::gpu::layout_check` also echoes four small uniform structs: `GpuReduceParams`,
// `GpuWavefrontParams`, `GpuHdrEnvDims` and `GpuDistDims`. Each has its own binding pair and entry
// point, as for `GpuTransportParams`.

@group(0) @binding(2) var<storage, read> in_reduce_params: GpuReduceParams;
@group(0) @binding(3) var<storage, read_write> out_reduce_params: GpuReduceParams;

@compute @workgroup_size(1)
fn echo_reduce_params() {
    out_reduce_params.num_pixels = in_reduce_params.num_pixels;
    out_reduce_params.num_samples = in_reduce_params.num_samples;
    out_reduce_params.lost_tail = in_reduce_params.lost_tail;
    out_reduce_params._pad1 = in_reduce_params._pad1;
}

@group(0) @binding(4) var<storage, read> in_wavefront_params: GpuWavefrontParams;
@group(0) @binding(5) var<storage, read_write> out_wavefront_params: GpuWavefrontParams;

@compute @workgroup_size(1)
fn echo_wavefront_params() {
    out_wavefront_params.chunk_rays = in_wavefront_params.chunk_rays;
    out_wavefront_params.active_count = in_wavefront_params.active_count;
    out_wavefront_params.bounce = in_wavefront_params.bounce;
    out_wavefront_params.workgroup_count = in_wavefront_params.workgroup_count;
}

@group(0) @binding(6) var<storage, read> in_hdr_env_dims: GpuHdrEnvDims;
@group(0) @binding(7) var<storage, read_write> out_hdr_env_dims: GpuHdrEnvDims;

@compute @workgroup_size(1)
fn echo_hdr_env_dims() {
    out_hdr_env_dims.width = in_hdr_env_dims.width;
    out_hdr_env_dims.height = in_hdr_env_dims.height;
    out_hdr_env_dims._pad0 = in_hdr_env_dims._pad0;
    out_hdr_env_dims._pad1 = in_hdr_env_dims._pad1;
}

@group(0) @binding(8) var<storage, read> in_dist_dims: GpuDistDims;
@group(0) @binding(9) var<storage, read_write> out_dist_dims: GpuDistDims;

@compute @workgroup_size(1)
fn echo_dist_dims() {
    out_dist_dims.width = in_dist_dims.width;
    out_dist_dims.height = in_dist_dims.height;
    out_dist_dims.marginal_func_int = in_dist_dims.marginal_func_int;
    out_dist_dims._pad0 = in_dist_dims._pad0;
}
