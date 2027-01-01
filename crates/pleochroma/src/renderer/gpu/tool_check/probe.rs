//! The Tier 2 tool probe of [`super`]: the query and answer records of
//! `shaders/tool_probe.wgsl` and the pipeline that runs them against the megakernel's own
//! bindings.

use bytemuck::{Pod, Zeroable};
use glam::Vec3;

use super::ROUNDING_RADIUS;
use crate::{
    geometry::{
        GpuFacetPlane,
        tool::{ToolPrimitive, pack_planes_and_tools},
    },
    optics::raytracer::Ray,
    renderer::{
        buffers::GpuTransportParams,
        gpu::{
            GpuContext, compute,
            frame::SHADER_SRC,
            self_check_error::{InCheck, SelfCheck},
        },
    },
};

/// The probe kernel, appended to [`SHADER_SRC`].
const PROBE_WGSL: &str = include_str!("../../shaders/tool_probe.wgsl");

/// One probe query, 64 bytes -- `ToolProbeCase` in `tool_probe.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(in crate::renderer::gpu) struct ProbeCase {
    pub(super) origin: [f32; 4],
    pub(super) dir: [f32; 4],
    pub(super) mode: [u32; 4],
    /// The direction the ray travels in (mode 2 only).
    pub(super) travel: [f32; 4],
}

/// One probe answer, 32 bytes -- `ToolProbeOut` in `tool_probe.wgsl`. For an intersection,
/// `a = (hit, t, facet_idx, side)` with `side` the `HIT_SIDE_*` code of `HitInfo`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(in crate::renderer::gpu) struct ProbeOut {
    pub(in crate::renderer::gpu) a: [f32; 4],
    pub(in crate::renderer::gpu) b: [f32; 4],
}

impl ProbeCase {
    pub(in crate::renderer::gpu) const fn intersect(ray: Ray) -> Self {
        Self {
            origin: [ray.origin.x, ray.origin.y, ray.origin.z, 0.0],
            dir: [ray.dir.x, ray.dir.y, ray.dir.z, 0.0],
            mode: [0; 4],
            travel: [0.0; 4],
        }
    }

    /// `interior_exit_hit_tools` of the ray (probe mode 4).
    #[cfg(test)]
    pub(super) const fn lost_exit(ray: Ray) -> Self {
        Self {
            origin: [ray.origin.x, ray.origin.y, ray.origin.z, 0.0],
            dir: [ray.dir.x, ray.dir.y, ray.dir.z, 0.0],
            mode: [4, 0, 0, 0],
            travel: [0.0; 4],
        }
    }

    /// `interior_exit_hit` of the ray: the planar nearest-facing-plane rule (probe
    /// mode 5).
    #[cfg(test)]
    pub(super) const fn interior_exit(ray: Ray) -> Self {
        Self {
            origin: [ray.origin.x, ray.origin.y, ray.origin.z, 0.0],
            dir: [ray.dir.x, ray.dir.y, ray.dir.z, 0.0],
            mode: [5, 0, 0, 0],
            travel: [0.0; 4],
        }
    }

    #[cfg(test)]
    pub(super) const fn interval(ray: Ray, index: u32) -> Self {
        let mut case = Self::intersect(ray);
        case.mode = [6, index, 0, 0];
        case
    }

    #[cfg(test)]
    pub(super) const fn surface(p: Vec3, index: u32) -> Self {
        let mut case = Self::contains(p);
        case.mode = [7, index, 0, 0];
        case
    }

    pub(super) const fn contains(p: Vec3) -> Self {
        Self {
            origin: [p.x, p.y, p.z, 0.0],
            dir: [0.0; 4],
            mode: [1, 0, 0, 0],
            travel: [0.0; 4],
        }
    }

    pub(super) fn shading(point: Vec3, facet: usize, normal: Vec3, travel: Vec3) -> Self {
        Self {
            origin: [point.x, point.y, point.z, ROUNDING_RADIUS],
            dir: [normal.x, normal.y, normal.z, 0.0],
            mode: [
                2,
                u32::try_from(facet).expect("a facet index fits u32"),
                0,
                0,
            ],
            travel: [travel.x, travel.y, travel.z, 0.0],
        }
    }

    /// `restart_before_crossed_facet` of the ray (probe mode 8).
    #[cfg(test)]
    pub(in crate::renderer::gpu) const fn restart(ray: Ray, inside: bool, radius: f32) -> Self {
        let mut case = Self::intersect(ray);
        case.origin[3] = radius;
        case.mode = [8, inside as u32, 0, 0];
        case
    }
}

/// The probe pipeline: the megakernel source plus `tool_probe.wgsl`, compiled once.
pub(in crate::renderer::gpu) struct ToolProbe<'a> {
    ctx: &'a GpuContext,
    pipeline: wgpu::ComputePipeline,
}

impl<'a> ToolProbe<'a> {
    pub(in crate::renderer::gpu) fn new(ctx: &'a GpuContext) -> Self {
        let source = format!("{SHADER_SRC}\n{PROBE_WGSL}");
        let pipeline = compute::create_compute_pipeline(
            &ctx.device,
            "concave tool probe",
            &source,
            "tool_probe_main",
        );
        Self { ctx, pipeline }
    }

    /// Runs `cases` against the stone `planes` minus `tools`, packed exactly as the renderer
    /// packs them.
    ///
    /// # Errors
    ///
    /// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the
    /// probe when the dispatch or the readback fails or the context recorded a GPU failure.
    pub(in crate::renderer::gpu) fn run(
        &self,
        planes: &[GpuFacetPlane],
        tools: &[ToolPrimitive],
        cases: &[ProbeCase],
    ) -> SelfCheck<Vec<ProbeOut>> {
        let tool_count = u32::try_from(tools.len()).expect("a few tools");
        self.run_with_tool_count(planes, tools, cases, tool_count)
    }

    /// [`Self::run`] with `num_tools` in the uniform set to `tool_count`, which a wrong upload
    /// can make larger than the records packed behind the planes.
    pub(super) fn run_with_tool_count(
        &self,
        planes: &[GpuFacetPlane],
        tools: &[ToolPrimitive],
        cases: &[ProbeCase],
        tool_count: u32,
    ) -> SelfCheck<Vec<ProbeOut>> {
        if cases.is_empty() {
            return Ok(Vec::new());
        }
        let device = &self.ctx.device;
        let packed = pack_planes_and_tools(planes, tools);
        let params = GpuTransportParams::new(
            0,
            1,
            0,
            0,
            0.0,
            crate::renderer::buffers::StudioLight::NONE,
            [1.0; 3],
        )
        .with_tool_count(tool_count);
        let params_buf = compute::upload(
            device,
            "tool probe params",
            std::slice::from_ref(&params),
            wgpu::BufferUsages::UNIFORM,
        );
        let planes_buf = compute::upload(
            device,
            "tool probe planes + tools",
            &packed[..],
            wgpu::BufferUsages::STORAGE,
        );
        let cases_buf = compute::upload(
            device,
            "tool probe cases",
            cases,
            wgpu::BufferUsages::STORAGE,
        );
        let out_buf = compute::zeroed_buffer::<ProbeOut>(
            device,
            "tool probe output",
            cases.len(),
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let bind_group = compute::bind_buffers(
            device,
            "tool probe bind group",
            &self.pipeline,
            &[
                (1, &params_buf),
                (3, &planes_buf),
                (90, &cases_buf),
                (91, &out_buf),
            ],
        );
        let workgroups = u32::try_from(cases.len())
            .expect("a few thousand cases")
            .div_ceil(64);
        compute::dispatch_and_wait(
            device,
            &self.ctx.queue,
            &self.pipeline,
            &bind_group,
            (workgroups, 1, 1),
        )
        .in_check("tool_check::ToolProbe::run")?;
        self.ctx
            .checked_readback(&out_buf, cases.len(), "tool_check::ToolProbe::run")
    }
}
