// ---------------------------------------------------------------------------------
// Zoned absorption, unit 1 of 3: the zone table.
//
// `build.rs` appends the three `shaders/zoning/*.wgsl` units to the transport shaders
// (and patches the two anchor sites named in `build.rs`).
//
// The structs below are the WGSL twins of `renderer::buffers::zoning`'s
// `GpuZoneHeader`/`GpuZoneShape`/`GpuZoneAbsorption`/`GpuZoneTable`. The table is a
// trailing field (`zones`) of `GpuGemMaterial`, appended at byte offset 592, so every
// earlier material field keeps its offset. Sizes: header 80, shape 112 (x4), absorption
// 400 (x4), side normals 24 x 16 = 384, Gauss pairs 8 x 8 = 64, table 2576. `renderer::gpu::layout_check::run_zone_table`
// proves the layout byte for byte against the Rust structs on a device.
//
// `AbsorptionBand` is declared in `transport_physics/03_dispersion_absorption_frosted.wgsl`.
// ---------------------------------------------------------------------------------

// Shape discriminants -- the `K_*` constants of `optics::zoning::kernels` (a unit test
// compares them).
const ZONE_KIND_NONE: u32 = 0u;
const ZONE_KIND_HALF: u32 = 1u;
const ZONE_KIND_SLAB: u32 = 2u;
const ZONE_KIND_CYL: u32 = 3u;
const ZONE_KIND_PRISM: u32 = 4u;
const ZONE_KIND_SECTOR: u32 = 5u;

// `GpuZoneShape::flags` bits.
const ZONE_FLAG_WIDE: u32 = 1u;
const ZONE_FLAG_FULL: u32 = 2u;

// Number of shaped zones the table holds (`optics::zoning::MAX_ZONES`).
const ZONE_MAX: u32 = 4u;

// Per-zone slots of the length tables: the base zone plus `ZONE_MAX` shaped zones
// (`optics::zoning::MAX_ZONES + 1`; a unit test compares them).
const ZONE_SLOTS: u32 = 5u;

// Points of the Gauss-Legendre rule of the soft bands (`ZONE_GAUSS_POINTS` of
// `renderer::buffers::zoning`; a unit test compares them).
const ZONE_GL_POINTS: u32 = 8u;

struct GpuZoneHeader {
    // Shaped zones in use; 0 means the material is unzoned for the shader.
    zone_count: u32,
    // Boundary softness in mm; 0 is sharp.
    softness: f32,
    // Gauss-Legendre pieces per boundary band (`renderer::buffers::GPU_SOFT_SUBDIV`).
    soft_subdiv: u32,
    _pad: u32,
    // Zone frame translation (.w unused).
    origin: vec4<f32>,
    // Rows of the transposed frame rotation (.w unused): local_i = row_i . (p - origin).
    row0: vec4<f32>,
    row1: vec4<f32>,
    row2: vec4<f32>,
}

struct GpuZoneShape {
    kind: u32,
    n_sides: u32,
    flags: u32,
    _pad: u32,
    // Axis point.
    p: vec4<f32>,
    // Plane normal or axis direction.
    d: vec4<f32>,
    // Axis reference directions.
    u: vec4<f32>,
    v: vec4<f32>,
    // Half space: x0 = offset. Slab: x0 = offset_min, x1 = offset_max. Tube/prism:
    // x0 = r_in, x1 = r_out, prism x2 = phase.
    x: vec4<f32>,
    // Sector: (e0.x, e0.y, e1.x, e1.y), the unit directions of angle_from / angle_to in
    // the (u, v) plane.
    e: vec4<f32>,
}

struct GpuZoneAbsorption {
    o_ray_band_count: u32,
    e_ray_band_count: u32,
    has_beta_ray: u32,
    beta_ray_band_count: u32,
    o_ray_bands: array<AbsorptionBand, 8>,
    e_ray_bands: array<AbsorptionBand, 8>,
    beta_ray_bands: array<AbsorptionBand, 8>,
}

struct GpuZoneTable {
    header: GpuZoneHeader,
    shapes: array<GpuZoneShape, 4>,
    absorption: array<GpuZoneAbsorption, 4>,
    // The prism side normals, two (cos, sin) pairs per entry: entry j * 6 + k / 2 holds side k
    // of zone j (.xy for even k, .zw for odd k). Computed on the host with the f32 expressions
    // of `ZoneKernelF32`, so the kernel calls no sin or cos. Unused entries are zero.
    sides: array<vec4<f32>, 24>,
    // (.x node, .y weight) of the 8-point Gauss-Legendre rule, the host's
    // `ZoneKernelF32::GAUSS_NODES/GAUSS_WEIGHTS`.
    gauss: array<vec2<f32>, ZONE_GL_POINTS>,
}
