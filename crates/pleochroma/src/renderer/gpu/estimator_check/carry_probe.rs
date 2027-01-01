//! Tier 2 parity of the light-MIS carry between the megakernel and the CPU tracer.
//!
//! The carry is the density of the competing direction proposal a bounce hands to the next one:
//! a scatter chain (kept only across a transmission of an isotropic material) or a ground lobe
//! (valid for an immediate miss only). The GPU holds it in `pending_light_mis` (scatter negative,
//! ground positive, none zero); the CPU holds it as `LightMis` and records the same signed value
//! per loop iteration in `PathEvents::carry_log`.
//!
//! The GPU side is `bounce_carry_probe_main` of `shaders/nee_probe.wgsl`: the shipped
//! `transport_bounce_step` on the real bindings, appended to the megakernel source, writing the
//! carry and the inside flag after every surviving bounce into the debug output slots. The CPU
//! side traces the same camera rays (same seeds, jitter and hero draws) through the attributed
//! entry point. Both run the HDR map scene, where NEE is on.
//!
//! A path of one side can leave its twin's by an f32 rounding at a branch decision. Each bounce
//! therefore also records the arm it took (side of the surface, eigenmode, direction), which no
//! density enters. The comparison follows each pair of logs while the arms agree: the first
//! bounce whose arm differs counts as `diverged`; on equal arms another carry KIND (none,
//! scatter, ground) or a density further off than [`REL_TOLERANCE`] is a mismatch.

use super::{
    HERO_WAVELENGTH_ROTATION_STREAM, MaterialForDispatch, OpticsTables,
    PIXEL_JITTER_X_ROTATION_STREAM, PIXEL_JITTER_Y_ROTATION_STREAM, SceneBuffersForDispatch,
    TraceRay, camera_params_for, cranley_patterson_rotate, dispatch_class, hash_u32,
    low_discrepancy_base2, radical_inverse_base, round_brilliant_planes, test_camera,
};
use crate::{
    geometry::tool::{PreparedTools, StoneGeometry},
    optics::{
        materials::GemMaterial,
        raytracer::{
            EnvironmentSource, FacetFinish, PathEvents, TraceRequest, intersect::build_plane_soa,
            trace_spectral_ray_attributed_soa_geom,
        },
    },
    renderer::{
        buffers::{
            GpuGemMaterial, GpuTransportParams, StudioLight, encode_facet_finishes,
            transport_env_mode,
        },
        env_map_gpu::HdrEnvGpuData,
        gpu::{
            GpuContext, compute,
            environment_check::build_hdr_test_map,
            frame,
            self_check_error::{InCheck, SelfCheck},
        },
    },
};
use glam::Vec3;

#[cfg(test)]
mod tests;

/// Pixels across, pixels down and samples per pixel of the probe dispatch: 1024 paths.
pub(super) const SHAPE: (u32, u32, u32) = (16, 16, 4);

/// Bounces recorded per path: the slot count of `bounce_carry_probe_main`.
const BOUNCES: u32 = 8;

/// The value of a slot whose bounce ended the path (`CARRY_PROBE_SENTINEL` of the probe).
const UNRECORDED: f32 = 1.0e30;

/// Relative tolerance of two carry densities of the same direction: both sides evaluate the same
/// closed form (the Henyey-Greenstein phase, the ground lobe density) in f32 with a few
/// transcendental calls, a relative error of order `1e-6`; `1e-3` leaves room for the direction
/// itself to differ by the rounding of the path up to that bounce.
const REL_TOLERANCE: f32 = 1e-3;

/// Largest difference per direction component of the same arm: far above the rounding of a path
/// and of the probe's 16-bit packing, far below the angle between two arms.
const DIRECTION_TOLERANCE: f32 = 2e-4;

/// The carry log of every path of the probe dispatch, as the GPU wrote it.
pub(super) struct GpuCarryLog {
    carry: Vec<f32>,
    state: Vec<f32>,
    direction_x: Vec<f32>,
    direction_yz: Vec<u32>,
}

/// The GPU slots of one path, one entry per bounce.
#[derive(Clone, Copy)]
pub(super) struct GpuPath<'a> {
    /// The signed carry, or the sentinel where the path had ended.
    pub carry: &'a [f32],
    /// Inside flag (1) plus extraordinary flag (2).
    pub state: &'a [f32],
    /// The x component of the direction after the bounce.
    pub direction_x: &'a [f32],
    /// Its y and z components, as `pack2x16snorm`.
    pub direction_yz: &'a [u32],
}

/// The direction of slot `bounce`, unpacked as `unpack2x16snorm` does.
fn gpu_direction(path: GpuPath<'_>, bounce: usize) -> Vec3 {
    let [y0, y1, z0, z1] = path.direction_yz[bounce].to_le_bytes();
    let snorm = |low, high| (f32::from(i16::from_le_bytes([low, high])) / 32767.0).max(-1.0);
    Vec3::new(path.direction_x[bounce], snorm(y0, y1), snorm(z0, z1))
}

/// The GPU carry log of the stone of `material` with the facet `finishes` (empty: all polished).
///
/// # Errors
///
/// The failure of the dispatch or of a readback.
pub(super) fn gpu_carry_log(
    ctx: &GpuContext,
    material: &GemMaterial,
    finishes: &[FacetFinish],
) -> SelfCheck<GpuCarryLog> {
    let (width, height, samples) = SHAPE;
    let tuples = (width * height * samples) as usize;
    let planes = round_brilliant_planes();
    let gpu_material = GpuGemMaterial::encode(material);
    let gpu_finishes = encode_facet_finishes(finishes, planes.len());
    let map = build_hdr_test_map();
    let hdr_env = HdrEnvGpuData::upload(&ctx.device, &map).expect("the HDR test map uploads");
    let camera_params = camera_params_for(&test_camera(), width, height, samples);
    // Bit 0 of `write_debug_buffers` is cleared, so `transport_finalize_ray` leaves the debug
    // slots to the probe.
    let params = GpuTransportParams::new(
        width * height,
        BOUNCES,
        0,
        transport_env_mode::HDR_MAP,
        0.0,
        StudioLight::new(0.0, 1.0, 1.0, 0.0, 0.0),
        Vec3::ONE.to_array(),
    )
    .with_debug_buffers_disabled();
    let class = dispatch_class(
        MaterialForDispatch {
            encoded: &gpu_material,
            class: frame::material_class::GENERIC,
        },
        &SceneBuffersForDispatch {
            planes: &planes,
            facet_finishes: &gpu_finishes,
            hdr_env: Some(&hdr_env),
            tray_shadow: None,
            tray_mirror: None,
        },
        OpticsTables::Off,
    );
    let source =
        frame::tray_shadow_source::megakernel_source_for(class).expect("the variant anchors match");
    let probe_source = format!("{source}\n{}", include_str!("../../shaders/nee_probe.wgsl"));
    let pipeline = compute::create_compute_pipeline_with_constants(
        &ctx.device,
        "bounce_carry_probe_main",
        &probe_source,
        "bounce_carry_probe_main",
        &frame::material_class::pipeline_constants(class),
    );
    let outputs = frame::TransportOutputs::new(&ctx.device, tuples);
    frame::encode_and_dispatch_with_tables(
        &frame::TransportDispatchArgs {
            ctx,
            pipeline: &pipeline,
            camera_params: &camera_params,
            params: &params,
            material: &gpu_material,
            planes: &planes,
            facet_finishes: &gpu_finishes,
            outputs: &outputs,
            hdr_env: &hdr_env,
            tray_shadow: None,
        },
        None,
        tuples,
    )
    .in_check("estimator_check::carry_probe")?;
    let read = |buffer: &wgpu::Buffer| {
        ctx.checked_readback::<f32>(buffer, tuples * 8, "estimator_check::carry_probe")
    };
    Ok(GpuCarryLog {
        carry: read(outputs.radiance())?,
        state: read(outputs.lambdas())?,
        direction_x: read(outputs.path_pdf())?,
        direction_yz: ctx.checked_readback::<u32>(
            outputs.compat(),
            tuples * 8,
            "estimator_check::carry_probe",
        )?,
    })
}

/// The CPU carry log of every path of the probe dispatch, in the GPU's tuple order
/// (`pixel * samples + sample`): the camera rays, seeds, jitter and hero draws of
/// `cpu_sample_xyz`, traced through the attributed entry point.
pub(super) fn cpu_carry_logs(material: &GemMaterial, finishes: &[FacetFinish]) -> Vec<PathEvents> {
    let (width, height, samples) = SHAPE;
    let camera = test_camera();
    let planes = round_brilliant_planes();
    let soa = build_plane_soa(&planes);
    let map = build_hdr_test_map();
    let environment = EnvironmentSource::hdr(&map);
    let mut logs = Vec::with_capacity((width * height * samples) as usize);
    for pixel in 0..width * height {
        let seeds = (
            low_discrepancy_base2(hash_u32(pixel ^ PIXEL_JITTER_X_ROTATION_STREAM)),
            low_discrepancy_base2(hash_u32(pixel ^ PIXEL_JITTER_Y_ROTATION_STREAM)),
            low_discrepancy_base2(hash_u32(pixel ^ HERO_WAVELENGTH_ROTATION_STREAM)),
        );
        for sample_num in 0..samples {
            let seed =
                hash_u32(pixel.wrapping_mul(0x9e37_79b9) ^ sample_num.wrapping_mul(0x85eb_ca6b));
            let jx = cranley_patterson_rotate(low_discrepancy_base2(sample_num), seeds.0) - 0.5;
            let jy = cranley_patterson_rotate(radical_inverse_base(sample_num, 3), seeds.1) - 0.5;
            let hero_rand = cranley_patterson_rotate(radical_inverse_base(sample_num, 5), seeds.2);
            let ray = camera.generate_ray(
                (pixel % width) as f32,
                (pixel / width) as f32,
                width as f32,
                height as f32,
                jx,
                jy,
            );
            let request = TraceRequest::new(
                TraceRay {
                    initial_ray: ray,
                    max_bounces: BOUNCES,
                    environment,
                    rng_seed: seed,
                    hero_rand,
                },
                StoneGeometry::planes_only(&planes),
                &soa,
                PreparedTools::none(),
                finishes,
            );
            logs.push(trace_spectral_ray_attributed_soa_geom(request, material, None).1);
        }
    }
    logs
}

/// What a comparison of CPU and GPU carry logs found.
#[derive(Debug, Default)]
pub(super) struct CarryParity {
    /// Bounces compared (both sides recorded them and took the same arm).
    pub compared: usize,
    /// Compared bounces holding a scatter carry (both sides).
    pub scatter: usize,
    /// Compared bounces holding a ground carry (both sides).
    pub ground: usize,
    /// A scatter carry that the next bounce still held after a transmission (both sides).
    pub scatter_kept_across_transmission: usize,
    /// A scatter carry that the next bounce dropped (no carry at all, both sides).
    pub scatter_dropped: usize,
    /// Paths that took different arms, or that one side had ended.
    pub diverged: usize,
    /// Bounces of equal arms whose carry kind or density differs between the two sides.
    pub mismatches: Vec<String>,
}

/// The kind of a signed carry: `-1` scatter, `0` none, `1` ground.
fn kind(carry: f32) -> i8 {
    if carry < 0.0 {
        -1
    } else {
        i8::from(carry > 0.0)
    }
}

/// Compares the CPU log of path `tuple` with the GPU's slots `gpu` (one path, [`BOUNCES`] slots
/// each), folding the result into `tally`.
pub(super) fn compare_path(
    tuple: usize,
    cpu: &PathEvents,
    gpu: GpuPath<'_>,
    tally: &mut CarryParity,
) {
    let mut previous: Option<(i8, bool)> = None;
    for bounce in 0..cpu.carry_len as usize {
        if gpu.carry[bounce] >= UNRECORDED {
            // The GPU path ended here; the CPU's goes on by a rounding of a branch decision.
            tally.diverged += 1;
            return;
        }
        let (cpu_value, cpu_inside) = cpu.carry_log[bounce];
        let (cpu_direction, cpu_extraordinary) = cpu.arm_log[bounce];
        let gpu_inside = gpu.state[bounce] % 2.0 > 0.5;
        let gpu_extraordinary = gpu.state[bounce] > 1.5;
        // The eigenmode means something inside the stone only.
        let same_arm = cpu_inside == gpu_inside
            && (!cpu_inside || cpu_extraordinary == gpu_extraordinary)
            && (cpu_direction - gpu_direction(gpu, bounce))
                .abs()
                .max_element()
                <= DIRECTION_TOLERANCE;
        if !same_arm {
            tally.diverged += 1;
            return;
        }
        let gpu_value = gpu.carry[bounce];
        if kind(cpu_value) != kind(gpu_value)
            || (cpu_value - gpu_value).abs() > REL_TOLERANCE * cpu_value.abs()
        {
            tally.mismatches.push(format!(
                "path {tuple} bounce {bounce}: cpu carry {cpu_value}, gpu carry {gpu_value}"
            ));
            return;
        }
        tally.compared += 1;
        let this = kind(gpu_value);
        match this {
            -1 => tally.scatter += 1,
            1 => tally.ground += 1,
            _ => {}
        }
        if let Some((before, inside_before)) = previous
            && before == -1
        {
            let inside_now = cpu_inside;
            if this == -1 && inside_now != inside_before {
                tally.scatter_kept_across_transmission += 1;
            } else if this == 0 {
                tally.scatter_dropped += 1;
            }
        }
        previous = Some((this, cpu_inside));
    }
}

/// Compares every path of the dispatch.
pub(super) fn compare_logs(cpu: &[PathEvents], gpu: &GpuCarryLog) -> CarryParity {
    let mut tally = CarryParity::default();
    for (tuple, events) in cpu.iter().enumerate() {
        compare_path(tuple, events, gpu.path(tuple), &mut tally);
    }
    tally
}

impl GpuCarryLog {
    /// The slots of path `tuple`.
    pub(super) fn path(&self, tuple: usize) -> GpuPath<'_> {
        let slots = tuple * 8..tuple * 8 + 8;
        GpuPath {
            carry: &self.carry[slots.clone()],
            state: &self.state[slots.clone()],
            direction_x: &self.direction_x[slots.clone()],
            direction_yz: &self.direction_yz[slots],
        }
    }

    /// Scales the carry density of slot `bounce` of path `tuple`, for the control that a wrong
    /// density on a matching path is reported.
    #[cfg(test)]
    pub(super) fn scale_carry(&mut self, tuple: usize, bounce: usize, factor: f32) {
        self.carry[tuple * 8 + bounce] *= factor;
    }
}
