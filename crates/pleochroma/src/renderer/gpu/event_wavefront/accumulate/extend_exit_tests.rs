//! The interior exit as the event wavefront's own extension kernel stores it: `ew_extend` runs
//! over hand-placed rays and the hit and continuation it leaves in the ray buffers are compared
//! with the CPU tracer.
//!
//! Skips cleanly if no GPU adapter is available, unless `PLEOCHROMA_REQUIRE_GPU=1` is set.

use glam::Vec3;

use super::{Cancellation, EventWavefrontRenderer, PreparedPass, chunk_transport_params};
use crate::{
    geometry::{
        GpuFacetPlane,
        tool::{PreparedTools, StoneGeometry, ToolPrimitive, pack_planes_and_tools},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, HitRecord, LightingPreset, Ray, build_plane_soa, intersect_stone,
            intersect_stone::{LostExit, lost_interior_exit},
            nearest_facing_plane_exit,
        },
    },
    renderer::{
        buffers::{EwHit, EwParams, EwRayChan, EwRayCore},
        frame_scene::FrameScene,
        gpu::{
            compute,
            event_wavefront::{
                EwKernel,
                chunk::{bind_kernel, scene_binding_bytes},
            },
            frame::classify_material,
            test_support::context_or_skip,
        },
    },
};

const RAYS: usize = 4;
const TAG_EXTEND: u32 = 1;
const TAG_SURFACE: u32 = 3;
const TAG_FINALIZE: u32 = 11;
const FLAG_INSIDE: u32 = 1;

/// One hand-placed ray and what the CPU tracer says about it.
struct Case {
    ray: Ray,
    /// Whether the ray is flagged as inside the stone.
    inside: bool,
    /// The exit the CPU finds; `None` for a ray without one.
    exit: Option<HitRecord>,
    /// The medium flag after the extension.
    inside_after: bool,
}

/// The unit cube, its tools and four rays.
struct Fixture {
    tools: Vec<ToolPrimitive>,
    cases: [Case; RAYS],
}

fn cube() -> Vec<GpuFacetPlane> {
    [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ]
    .into_iter()
    .map(|normal| GpuFacetPlane::new(normal, -0.5))
    .collect()
}

/// Without tools, rays along +X: just short of a facet, well inside, outside the stone, and
/// flagged inside with no facet ahead.
fn planar_fixture() -> Fixture {
    let planes = cube();
    let case = |x: f32, inside: bool| {
        let ray = Ray {
            origin: Vec3::new(x, 0.1, -0.2),
            dir: Vec3::X,
        };
        Case {
            ray,
            inside,
            exit: inside
                .then(|| nearest_facing_plane_exit(&planes, ray))
                .flatten(),
            inside_after: inside,
        }
    };
    Fixture {
        tools: Vec::new(),
        cases: [
            case(0.49995, true),
            case(0.0, true),
            case(2.0, false),
            case(0.50011, true),
        ],
    }
}

/// A ball dimple in the +Y face, rays along +Y: just short of the dimple, well inside, flagged
/// inside but in the cavity, and outside the stone.
fn tool_fixture() -> Fixture {
    let planes = cube();
    let tools = vec![ToolPrimitive::ball(Vec3::new(0.0, 0.5, 0.0), 0.2)];
    let up = |y: f32| Ray {
        origin: Vec3::new(0.0, y, 0.0),
        dir: Vec3::Y,
    };
    let soa = build_plane_soa(&planes);
    let near = up(0.3 - 5e-5);
    let near_exit = match lost_interior_exit(near, &soa, planes.len(), &PreparedTools::new(&tools))
    {
        LostExit::Exit(hit) => Some(hit),
        LostExit::Outside => None,
    };
    let ordinary = up(0.0);
    let geometry = StoneGeometry {
        planes: &planes,
        tools: &tools,
    };
    let cases = [
        Case {
            ray: near,
            inside: true,
            exit: near_exit,
            inside_after: true,
        },
        Case {
            ray: ordinary,
            inside: true,
            exit: intersect_stone(ordinary, geometry),
            inside_after: true,
        },
        Case {
            ray: up(0.35),
            inside: true,
            exit: None,
            inside_after: false,
        },
        Case {
            ray: up(2.0),
            inside: false,
            exit: None,
            inside_after: false,
        },
    ];
    Fixture { tools, cases }
}

/// Runs `ew_extend` of `renderer` over the fixture's rays and returns their records.
fn extend(
    renderer: &mut EventWavefrontRenderer,
    fixture: &Fixture,
) -> (Vec<EwRayCore>, Vec<EwHit>) {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = cube();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in material");
    let scene = FrameScene {
        camera: &camera,
        width: 4,
        height: 1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 6,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let tool_count = u32::try_from(fixture.tools.len()).expect("a few tools");
    let packed = pack_planes_and_tools(&planes, &fixture.tools);
    let class = renderer.supported_class(classify_material(&material));
    let surface = renderer
        .prepare_surface(&scene, fixture.tools.len(), packed.len())
        .expect("the cube has an admissible surface");
    let kernels = [EwKernel::Extend];
    let pass = PreparedPass {
        packed: &packed,
        surface: &surface,
        kernels: &kernels,
        tool_count,
        material_class: class,
        bounce_budget: 6,
        cancel: Cancellation::default(),
    };
    renderer.upload_scene(&scene, pass, 1).expect("the upload");
    pollster::block_on(renderer.compile_kernels(&kernels, class)).expect("the extension kernel");
    renderer.ensure_chunk_buffers(RAYS, RAYS);

    let params = chunk_transport_params(&scene, tool_count, 6, 0, RAYS, 0)
        .with_estimator(renderer.frame_estimator(), surface.ideal);
    let mut cores = [<EwRayCore as bytemuck::Zeroable>::zeroed(); RAYS];
    let mut channels = [<EwRayChan as bytemuck::Zeroable>::zeroed(); RAYS];
    for ((core, channel), case) in cores.iter_mut().zip(&mut channels).zip(&fixture.cases) {
        core.origin = case.ray.origin.extend(0.0).to_array();
        core.dir = case.ray.dir.extend(0.0).to_array();
        core.k = core.dir;
        let flags = if case.inside { FLAG_INSIDE } else { 0 };
        core.ray_meta = [flags, 7, TAG_EXTEND, 0];
        channel.lambdas = [550.0; 8];
        channel.stokes = [[1.0, 0.0, 0.0, 0.0]; 8];
    }

    let scene_buffers = renderer.scene_buffers.as_ref().expect("uploaded");
    let chunk_buffers = renderer.chunk_buffers.as_ref().expect("allocated");
    let queue = &renderer.ctx.queue;
    queue.write_buffer(&scene_buffers.params, 0, bytemuck::bytes_of(&params));
    queue.write_buffer(
        &chunk_buffers.ew_params,
        0,
        bytemuck::bytes_of(&EwParams {
            chunk_rays: 4,
            ..EwParams::default()
        }),
    );
    queue.write_buffer(&chunk_buffers.ray_core, 0, bytemuck::cast_slice(&cores));
    queue.write_buffer(&chunk_buffers.ray_chan, 0, bytemuck::cast_slice(&channels));
    let pipeline = renderer
        .pipelines
        .get(EwKernel::Extend, class)
        .expect("built above");
    let bind = bind_kernel(
        &renderer.ctx.device,
        pipeline,
        EwKernel::Extend,
        scene_buffers,
        chunk_buffers,
        scene_binding_bytes(scene_buffers.planes_len),
        class,
    );
    let mut encoder = renderer
        .ctx
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut compute_pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        compute_pass.set_pipeline(pipeline);
        compute_pass.set_bind_group(0, &bind, &[]);
        compute_pass.dispatch_workgroups(1, 1, 1);
    }
    compute::submit_detached(queue, Some(encoder.finish())).expect("the extension dispatch");
    let records = renderer
        .ctx
        .checked_readback(&chunk_buffers.ray_core, RAYS, "extension rays")
        .expect("the ray records");
    let hits = renderer
        .ctx
        .checked_readback(&chunk_buffers.ray_hit, RAYS, "extension hits")
        .expect("the hit records");
    (records, hits)
}

/// Whether the stored hit, medium and next stage of every ray are the CPU tracer's.
fn matches_cpu(fixture: &Fixture, cores: &[EwRayCore], hits: &[EwHit]) -> Result<(), String> {
    for (ray, ((core, hit), case)) in cores.iter().zip(hits).zip(&fixture.cases).enumerate() {
        let inside = core.ray_meta[0] & FLAG_INSIDE != 0;
        if inside != case.inside_after {
            return Err(format!("ray {ray}: inside {inside} after the extension"));
        }
        let tag = core.ray_meta[2];
        let same = case.exit.map_or_else(
            || hit.misc[0] == 0 && tag == TAG_FINALIZE,
            |cpu| {
                hit.misc[0] == 1
                    && usize::try_from(hit.split[2]) == Ok(cpu.facet_idx)
                    && (hit.hit_point[3] - cpu.t).abs() < 1e-6
                    && Vec3::from_slice(&hit.hit_normal[..3]).distance(cpu.normal) < 1e-6
                    && tag == TAG_SURFACE
            },
        );
        if !same {
            return Err(format!(
                "ray {ray}: hit {} facet {} t {} stage {tag}, CPU {:?}",
                hit.misc[0], hit.split[2], hit.hit_point[3], case.exit
            ));
        }
    }
    Ok(())
}

/// The extension kernel stores the exit of a ray just short of a boundary as the CPU
/// tracer finds it and sends it to the surface stage, with and without tools; an ordinary exit,
/// an outside ray and a flagged ray without an exit are the controls. The same kernel built to
/// discard the recovered exit fails the comparison.
#[test]
fn ew_extend_keeps_the_recovered_interior_exit() {
    let name = "ew_extend_keeps_the_recovered_interior_exit";
    let rules = [
        (
            planar_fixture(),
            "hit = interior_exit_hit((*s).origin, (*s).dir);",
            "_ = interior_exit_hit((*s).origin, (*s).dir);",
        ),
        (
            tool_fixture(),
            "hit = interior_exit_hit_tools((*s).origin, (*s).dir);",
            "_ = interior_exit_hit_tools((*s).origin, (*s).dir);",
        ),
    ];
    for (fixture, used, discarded) in rules {
        assert!(fixture.cases[0].exit.is_some(), "premise: a near exit");
        assert!(fixture.cases[1].exit.is_some(), "premise: an ordinary exit");
        let (Some(ctx), Some(broken_ctx)) = (context_or_skip(name), context_or_skip(name)) else {
            return;
        };
        let mut renderer = EventWavefrontRenderer::new(ctx);
        let (cores, hits) = extend(&mut renderer, &fixture);
        assert_eq!(matches_cpu(&fixture, &cores, &hits), Ok(()));

        let mut broken = EventWavefrontRenderer::new(broken_ctx);
        broken.pipelines.patch_sources(used, discarded);
        let (cores, hits) = extend(&mut broken, &fixture);
        let difference =
            matches_cpu(&fixture, &cores, &hits).expect_err("a discarded exit was accepted");
        assert!(difference.starts_with("ray 0:"), "{difference}");
    }
}
