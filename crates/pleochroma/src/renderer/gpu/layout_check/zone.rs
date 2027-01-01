//! Zone table and zone kernel echoes of the layout self-test: the WGSL twins of
//! `renderer::buffers::GpuZoneTable` and of the zone kernel.

use super::{LayoutCheckResult, diff_bytes, small};
use crate::renderer::{
    buffers::{GpuAbsorptionBand, GpuGemMaterial},
    gpu::{
        compute,
        self_check_error::{InCheck, SelfCheck},
    },
};

/// The zone-table echo shader with the zone-table struct declarations it copies (the table
/// unit is the very file the transport shaders are built from), assembled by `build.rs`.
const ZONE_TABLE_SHADER_SRC: &str =
    include_str!(concat!(env!("OUT_DIR"), "/zone_table_echo.generated.wgsl"));

// The table sits at the end of `GpuGemMaterial`; the byte offsets the echo is judged against.
const _: () = {
    use crate::renderer::buffers::{GpuZoneAbsorption, GpuZoneHeader, GpuZoneShape, GpuZoneTable};
    assert!(size_of::<GpuZoneHeader>() == 80);
    assert!(size_of::<GpuZoneShape>() == 112);
    assert!(size_of::<GpuZoneAbsorption>() == 400);
    assert!(size_of::<GpuZoneTable>() == 80 + 4 * 112 + 4 * 400 + 24 * 16 + 8 * 8);
    assert!(size_of::<GpuZoneTable>() == 2576);
    // The zone table and the blocks after it start where the earlier fields end (byte 592).
    assert!(core::mem::offset_of!(GpuGemMaterial, zones) == 592);
    assert!(
        core::mem::offset_of!(GpuGemMaterial, biaxial_curves) == 592 + size_of::<GpuZoneTable>()
    );
    assert!(
        core::mem::offset_of!(GpuGemMaterial, inclusions)
            == 592
                + size_of::<GpuZoneTable>()
                + size_of::<crate::renderer::buffers::GpuBiaxialCurves>()
    );
    assert!(
        size_of::<GpuGemMaterial>()
            == 592
                + size_of::<GpuZoneTable>()
                + size_of::<crate::renderer::buffers::GpuBiaxialCurves>()
                + size_of::<crate::renderer::buffers::GpuInclusionBlock>()
    );
};

/// The zone-kernel echo shader, the table declarations and the kernel under test (the
/// transport shaders' own `01_zone_table.wgsl` and `02_zone_kernel.wgsl`), assembled by
/// `build.rs`.
const ZONE_KERNEL_SHADER_SRC: &str =
    include_str!(concat!(env!("OUT_DIR"), "/zone_kernel_echo.generated.wgsl"));

/// One segment of [`run_zone_kernel_echo`]: `from` and `to` in stone millimetres (`w` unused),
/// the 32-byte `EchoSegment` of `zone_kernel_echo.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ZoneEchoSegment {
    /// Segment start, `.w` unused.
    pub from: [f32; 4],
    /// Segment end, `.w` unused.
    pub to: [f32; 4],
}

/// Evaluates the WGSL zone kernel (`zone_lengths` of `02_zone_kernel.wgsl`) for every segment
/// against `table` and returns the five per-zone lengths of each, in segment order.
///
/// The twin check of the kernel: compare the result with `ZoneKernelF32::lengths` (see
/// `gpu_backend::zoned_tests`). The shader file is the one the transport shaders embed, so this
/// measures the production code, not a copy.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails, or when the context recorded a GPU failure (a
/// rejected dispatch leaves the output zeroed).
///
/// # Panics
///
/// On a bug in this crate's shader or struct correspondence, like [`super::run`].
pub fn run_zone_kernel_echo(
    ctx: &crate::renderer::gpu::GpuContext,
    table: &crate::renderer::buffers::GpuZoneTable,
    segments: &[ZoneEchoSegment],
) -> SelfCheck<Vec<[f32; 5]>> {
    if segments.is_empty() {
        return Ok(Vec::new());
    }
    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "zone_kernel_echo",
        ZONE_KERNEL_SHADER_SRC,
        "main",
    );
    let table_buf = compute::upload(
        &ctx.device,
        "zone_kernel_echo table",
        std::slice::from_ref(table),
        wgpu::BufferUsages::STORAGE,
    );
    let segment_buf = compute::upload(
        &ctx.device,
        "zone_kernel_echo segments",
        segments,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<[f32; 8]>(
        &ctx.device,
        "zone_kernel_echo lengths",
        segments.len(),
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "zone_kernel_echo bind group",
        &pipeline,
        &[(0, &table_buf), (1, &segment_buf), (2, &out_buf)],
    );
    // One 64-wide workgroup per 64 segments (`@workgroup_size(64)` in the shader).
    let groups = u32::try_from(segments.len().div_ceil(64)).expect("segment count fits u32");
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (groups, 1, 1),
    )
    .in_check("layout_check::run_zone_kernel_echo")?;
    let raw: Vec<[f32; 8]> = ctx.checked_readback(
        &out_buf,
        segments.len(),
        "layout_check::run_zone_kernel_echo",
    )?;
    Ok(raw
        .into_iter()
        .map(|r| [r[0], r[1], r[2], r[3], r[4]])
        .collect())
}

/// A [`GpuZoneTable`](crate::renderer::buffers::GpuZoneTable) with distinct, non-zero values in
/// every named field (padding left zero), so a swapped or shifted field cannot echo back
/// identical.
#[must_use]
pub fn sample_zone_table() -> crate::renderer::buffers::GpuZoneTable {
    use crate::renderer::buffers::GpuZoneTable;
    let mut t: GpuZoneTable = bytemuck::Zeroable::zeroed();
    let f = |base: f32, i: usize| (i as f32).mul_add(0.0625, base);
    t.header.zone_count = 3;
    t.header.softness = 0.371;
    t.header.soft_subdiv = 11;
    t.header.origin = [1.5, 2.25, 3.125, 4.0625];
    t.header.rows = [
        [0.11, 0.12, 0.13, 0.14],
        [0.21, 0.22, 0.23, 0.24],
        [0.31, 0.32, 0.33, 0.34],
    ];
    for (i, shape) in t.shapes.iter_mut().enumerate() {
        shape.kind = 1 + small(i);
        shape.n_sides = 3 + 2 * small(i);
        shape.flags = 1 + small(i) % 3;
        shape.p = [f(10.0, i), f(11.0, i), f(12.0, i), f(13.0, i)];
        shape.d = [f(20.0, i), f(21.0, i), f(22.0, i), f(23.0, i)];
        shape.u = [f(30.0, i), f(31.0, i), f(32.0, i), f(33.0, i)];
        shape.v = [f(40.0, i), f(41.0, i), f(42.0, i), f(43.0, i)];
        shape.x = [f(50.0, i), f(51.0, i), f(52.0, i), f(53.0, i)];
        shape.e = [f(60.0, i), f(61.0, i), f(62.0, i), f(63.0, i)];
    }
    for (i, side) in t.sides.iter_mut().enumerate() {
        *side = [f(70.0, i), f(71.0, i), f(72.0, i), f(73.0, i)];
    }
    for (i, pair) in t.gauss.iter_mut().enumerate() {
        *pair = [f(80.0, i), f(81.0, i)];
    }
    for (i, zone) in t.absorption.iter_mut().enumerate() {
        zone.o_ray_band_count = 1 + small(i);
        zone.e_ray_band_count = 2 + small(i);
        zone.has_beta_ray = small(i) % 2;
        zone.beta_ray_band_count = 3 + small(i);
        for (b, band) in zone.o_ray_bands.iter_mut().enumerate() {
            *band = GpuAbsorptionBand {
                center_nm: f(100.0f32.mul_add(i as f32, 400.0), b),
                width_nm: f(20.0 + i as f32, b),
                peak: f(1.0 + i as f32, b),
                shape: small(b % 2),
            };
        }
        for (b, band) in zone.e_ray_bands.iter_mut().enumerate() {
            *band = GpuAbsorptionBand {
                center_nm: f(100.0f32.mul_add(i as f32, 500.0), b),
                width_nm: f(30.0 + i as f32, b),
                peak: f(2.0 + i as f32, b),
                shape: small((b + 1) % 2),
            };
        }
        for (b, band) in zone.beta_ray_bands.iter_mut().enumerate() {
            *band = GpuAbsorptionBand {
                center_nm: f(100.0f32.mul_add(i as f32, 600.0), b),
                width_nm: f(40.0 + i as f32, b),
                peak: f(3.0 + i as f32, b),
                shape: small(b % 2),
            };
        }
    }
    t
}

/// The zone table's struct-echo self-test.
///
/// Uploads [`sample_zone_table`], has `shaders/zoning/zone_table_echo.wgsl` copy every named
/// field, and diffs the raw bytes (the mechanism of [`super::run`]). The table's offsets inside
/// `GpuGemMaterial` (592 on) are asserted at compile time above; this proves the table's
/// internal layout against what WGSL computes.
///
/// # Errors
///
/// As [`run_zone_kernel_echo`].
pub fn run_zone_table(ctx: &crate::renderer::gpu::GpuContext) -> SelfCheck<LayoutCheckResult> {
    use crate::renderer::buffers::GpuZoneTable;
    let sample = sample_zone_table();
    let input_bytes = bytemuck::bytes_of(&sample).to_vec();

    let pipeline = compute::create_compute_pipeline(
        &ctx.device,
        "zone_table_echo",
        ZONE_TABLE_SHADER_SRC,
        "main",
    );
    let input_buf = compute::upload(
        &ctx.device,
        "zone_table_echo input",
        std::slice::from_ref(&sample),
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let output_buf = compute::zeroed_buffer::<GpuZoneTable>(
        &ctx.device,
        "zone_table_echo output",
        1,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
    );
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "zone_table_echo bind group",
        &pipeline,
        &[(0, &input_buf), (1, &output_buf)],
    );
    compute::dispatch_and_wait(&ctx.device, &ctx.queue, &pipeline, &bind_group, (1, 1, 1))
        .in_check("layout_check::run_zone_table")?;

    let output: Vec<GpuZoneTable> =
        ctx.checked_readback(&output_buf, 1, "layout_check::run_zone_table")?;
    let output_bytes = bytemuck::bytes_of(&output[0]).to_vec();
    let mismatches = diff_bytes(&input_bytes, &output_bytes);
    Ok(LayoutCheckResult {
        input_bytes,
        output_bytes,
        mismatches,
    })
}
