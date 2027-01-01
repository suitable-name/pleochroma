//! The stages that need the device GPU: one function per group.

use super::{
    CACHE, Halt, PT_FIRST, PT_PICTURE, RT_BUILD, RT_PICTURE, RT_START, Reporter, first_line,
    rejected_note,
};
use glam::Vec3;
use pleochroma::{
    diag::{self, Engine, Step, StepGuard, StepKind},
    geometry::StandardGemCuts,
    optics::{materials::GemMaterial, raytracer::LightingPreset},
    renderer::{
        engine::{EngineSpec, RayOptions, RenderEngine},
        gpu::{
            GpuContext, compute,
            event_wavefront::{EventWavefrontRenderer, EwKernel, kernels::arms_for},
            frame::{classify_material, material_class},
            whitted::{CHUNK_PIXELS, WhittedGpuRange, WhittedGpuRenderer, WhittedGpuTurnLimits},
        },
    },
};
use pleochroma_web_core::{
    gpu_admission::browser_pass_class,
    scene::{
        CameraSpec, FinishSpec, LightingSpec, MaterialSpec, OwnedScene, SceneSpec, planes_to_data,
    },
};
use std::time::Instant;

/// Width of the tiny picture.
const TINY_WIDTH: u32 = 16;
/// Height of the tiny picture.
const TINY_HEIGHT: u32 = 12;

/// One pass class the Path-Traced groups build, with the material that has it.
struct Class {
    name: &'static str,
    material: &'static str,
    /// The pass class value, `None` when the material has no browser pass class.
    value: Option<u32>,
}

/// The three pass classes the phone traces with, as `ew_kernel_probe` builds them: a plain
/// stone of each kind (isotropic, uniaxial, biaxial) and the class the renderer picks for it.
fn classes() -> Vec<Class> {
    [
        ("isotropic", "Diamond"),
        ("uniaxial", "Sapphire"),
        ("biaxial", "Tanzanite"),
    ]
    .into_iter()
    .map(|(name, material)| Class {
        name,
        material,
        value: GemMaterial::by_name(material)
            .and_then(|gem| browser_pass_class(classify_material(&gem))),
    })
    .collect()
}

/// The kernels a pass class builds: every shared kernel and the arms of that class.
fn kernels_for(class: u32) -> Vec<EwKernel> {
    let arms = arms_for(class, true);
    EwKernel::ALL
        .into_iter()
        .filter(|kernel| !is_arm(*kernel) || arms.contains(kernel))
        .collect()
}

/// Whether `kernel` is one of the surface interaction arm kernels, which `arms_for` selects
/// per class.
const fn is_arm(kernel: EwKernel) -> bool {
    matches!(
        kernel,
        EwKernel::ArmFrosted
            | EwKernel::ArmTir
            | EwKernel::ArmUniEntry
            | EwKernel::ArmUniEntryTransmit
            | EwKernel::ArmUniEntryFinish
            | EwKernel::ArmUniInternal
            | EwKernel::ArmUniInternalTransmit
            | EwKernel::ArmGeneric
    )
}

/// The stage counts of the eight groups.
pub(super) fn totals() -> [u32; 8] {
    let count = |class: &Class| {
        class.value.map_or(1, |value| {
            u32::try_from(kernels_for(value).len()).unwrap_or(1)
        })
    };
    let classes = classes();
    let [iso, uni, bi] = [0, 1, 2].map(|i| classes.get(i).map_or(1, count));
    [iso, uni, bi, 3, 1, 1, 1, 3]
}

/// A graphics context the stages build on, replaced after a rejection.
struct Device {
    ctx: GpuContext,
}

impl Device {
    /// A fresh context, or the reason there is none.
    fn acquire() -> Result<Self, String> {
        GpuContext::acquire()
            .map(|ctx| Self { ctx })
            .map_err(|error| format!("no GPU device: {error}"))
    }

    /// The first failure the device recorded, `None` while it has none.
    fn failure(&self) -> Option<String> {
        diag::device_failure(&self.ctx)
    }
}

/// The breadcrumb step of one probe stage.
fn step(engine: Option<Engine>, label: &str, class: &str) -> StepGuard {
    diag::enter(&Step {
        kind: StepKind::ProbeStage,
        engine,
        label,
        class,
    })
}

/// The adapter line of the probe file.
fn adapter_line(dev: &Device) -> String {
    let info = dev.ctx.adapter.get_info();
    format!(
        "adapter {} ({:?}; driver {}, {}) · pipeline cache {}",
        info.name,
        info.backend,
        info.driver,
        info.driver_info,
        if dev
            .ctx
            .device
            .features()
            .contains(wgpu::Features::PIPELINE_CACHE)
        {
            "offered"
        } else {
            "not offered"
        },
    )
}

/// Runs every group in order.
pub(super) fn run_all(rep: &mut Reporter) -> Result<(), Halt> {
    let classes = classes();
    let mut dev = Device::acquire().map_err(Halt::Lost)?;
    rep.line(&adapter_line(&dev));
    for (offset, class) in classes.iter().enumerate() {
        shader_group(rep, &mut dev, PT_FIRST + offset, class)?;
    }
    path_picture_group(rep, &mut dev, &classes)?;
    drop(dev);
    ray_groups(rep)?;
    cache_group(rep, classes.first().and_then(|class| class.value))
}

/// Builds every kernel of one pass class, each fresh with no cache.
fn shader_group(
    rep: &mut Reporter,
    dev: &mut Device,
    idx: usize,
    class: &Class,
) -> Result<(), Halt> {
    rep.begin(idx);
    let Some(value) = class.value else {
        rep.end(idx, false, "No pass class for this kind of stone");
        return Ok(());
    };
    let constants = material_class::pipeline_constants(value);
    let mut done = 0;
    let mut rejected = Vec::new();
    for kernel in kernels_for(value) {
        if Reporter::cancelled() {
            return Err(Halt::Cancelled);
        }
        let entry = kernel.entry_point();
        let stage = format!("path-traced/{}/{entry}", class.name);
        let guard = step(Some(Engine::PathTraced), entry, class.name);
        let started = Instant::now();
        let built = build(dev, entry, kernel.source(), entry, &constants, None);
        drop(guard);
        match built {
            Ok(()) => {
                done += 1;
                rep.count(idx, done);
                rep.stage_ok(&stage, started);
            }
            Err(why) => {
                rep.stage_rejected(&stage, &why);
                rejected.push(format!("{entry} ({}): {}", class.name, first_line(&why)));
                // A rejected pipeline loses the whole device: take a fresh one.
                *dev = Device::acquire().map_err(Halt::Lost)?;
            }
        }
    }
    rep.end(idx, rejected.is_empty(), &rejected_note(&rejected));
    Ok(())
}

/// Builds `entry` of `source` with the pipeline-overridable `constants`, through `cache`
/// when one is given, and reports the device's failure when the driver rejected it.
fn build(
    dev: &Device,
    label: &str,
    source: &str,
    entry: &str,
    constants: &[(&str, f64)],
    cache: Option<&wgpu::PipelineCache>,
) -> Result<(), String> {
    let module = dev
        .ctx
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
    let pipeline = dev
        .ctx
        .device
        .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(label),
            layout: None,
            module: &module,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants,
                zero_initialize_workgroup_memory: true,
            },
            cache,
        });
    drop(pipeline);
    drop(module);
    dev.failure().map_or(Ok(()), Err)
}

/// A 16 by 12 scene of a plain round brilliant of `material`.
fn tiny_scene(material: &str, ray: bool) -> Result<OwnedScene, String> {
    let spec = SceneSpec {
        width: TINY_WIDTH,
        height: TINY_HEIGHT,
        planes: planes_to_data(&StandardGemCuts::standard_round_brilliant()),
        finishes: FinishSpec::AllPolished,
        material: MaterialSpec::catalogue(material),
        camera: CameraSpec {
            yaw: 0.6,
            pitch: 0.45,
            distance: 3.0,
        },
        lighting: LightingSpec {
            preset_index: LightingPreset::Daylight.index(),
            exposure: 1.0,
            light_yaw: 0.7,
            light_pitch: 0.8,
            backdrop_index: crate::design_props::backdrop_index(
                crate::settings::LightingSettings::default().backdrop,
            ),
            head_shadow_deg: 16.0,
            surface_glare: 1.0,
            hdr_yaw_deg: 0.0,
            hdr_follows_camera: false,
        },
        max_bounces: 12,
        hdr_id: None,
    };
    let mut scene = OwnedScene::build(&spec, None).map_err(|error| error.to_string())?;
    if ray {
        scene
            .set_engine(EngineSpec {
                engine: RenderEngine::RayTraced,
                ray: RayOptions::default(),
            })
            .map_err(|decline| decline.message().to_owned())?;
    }
    Ok(scene)
}

/// True when every value is finite and not negative, the rule a render applies to a pass.
fn sums_are_valid(sums: &[Vec3]) -> bool {
    sums.iter()
        .all(|sum| sum.is_finite() && sum.min_element() >= 0.0)
}

/// One sample of the tiny picture of `class` on the event wavefront.
fn path_picture(dev: &Device, class: &Class) -> Result<(), String> {
    let value = class
        .value
        .ok_or_else(|| "No pass class for this kind of stone".to_owned())?;
    let scene = tiny_scene(class.material, false)?;
    let mut renderer = EventWavefrontRenderer::new(dev.ctx.clone());
    renderer.set_surface_scene(&scene.surface_scene());
    let frame = scene.frame_scene();
    let mut sums = vec![Vec3::ZERO; (TINY_WIDTH * TINY_HEIGHT) as usize];
    let traced = pollster::block_on(renderer.accumulate_via_class_with_tools(
        &frame,
        scene.tools(),
        value,
        0,
        1,
        &mut sums,
    ));
    if let Some(why) = dev.failure() {
        return Err(why);
    }
    traced.map_err(|error| error.to_string())?;
    // The probe asks whether the driver draws a valid picture at all and shows none, so
    // what the pass lost to boundary solves says nothing to the user.
    drop(renderer.take_solve_report());
    if sums_are_valid(&sums) {
        Ok(())
    } else {
        Err("the picture holds non-finite or negative sums".to_owned())
    }
}

/// The Path-Traced tiny pictures, one per pass class, on the probe's device.
fn path_picture_group(
    rep: &mut Reporter,
    dev: &mut Device,
    classes: &[Class],
) -> Result<(), Halt> {
    rep.begin(PT_PICTURE);
    let mut done = 0;
    let mut rejected = Vec::new();
    for class in classes {
        if Reporter::cancelled() {
            return Err(Halt::Cancelled);
        }
        let stage = format!("path-traced/{}/picture", class.name);
        let guard = step(Some(Engine::PathTraced), "picture", class.name);
        let started = Instant::now();
        let traced = path_picture(dev, class);
        drop(guard);
        match traced {
            Ok(()) => {
                done += 1;
                rep.count(PT_PICTURE, done);
                rep.stage_ok(&stage, started);
            }
            Err(why) => {
                rep.stage_rejected(&stage, &why);
                rejected.push(format!("{}: {}", class.name, first_line(&why)));
                *dev = Device::acquire().map_err(Halt::Lost)?;
            }
        }
    }
    rep.end(PT_PICTURE, rejected.is_empty(), &rejected_note(&rejected));
    Ok(())
}

/// The three Ray-Traced groups: the device, the `whitted_main` build, one tiny picture.
fn ray_groups(rep: &mut Reporter) -> Result<(), Halt> {
    if Reporter::cancelled() {
        return Err(Halt::Cancelled);
    }
    rep.begin(RT_START);
    let guard = step(Some(Engine::RayTraced), "start", "");
    let started = Instant::now();
    let acquired = Device::acquire();
    drop(guard);
    let dev = match acquired {
        Ok(dev) => {
            rep.stage_ok("ray-traced/start", started);
            rep.end(RT_START, true, "");
            dev
        }
        Err(why) => {
            rep.stage_rejected("ray-traced/start", &why);
            rep.end(RT_START, false, &first_line(&why));
            return Ok(());
        }
    };
    if Reporter::cancelled() {
        return Err(Halt::Cancelled);
    }
    let Some(mut renderer) = ray_build(rep, &dev) else {
        return Ok(());
    };
    if Reporter::cancelled() {
        return Err(Halt::Cancelled);
    }
    rep.begin(RT_PICTURE);
    let guard = step(Some(Engine::RayTraced), "picture", "");
    let started = Instant::now();
    let traced = ray_picture(&mut renderer, &dev);
    drop(guard);
    match traced {
        Ok(()) => {
            rep.stage_ok("ray-traced/picture", started);
            rep.end(RT_PICTURE, true, "");
        }
        Err(why) => {
            rep.stage_rejected("ray-traced/picture", &why);
            rep.end(RT_PICTURE, false, &first_line(&why));
        }
    }
    Ok(())
}

/// Builds the Ray-Traced renderer on `dev`; `None` when the build was rejected.
fn ray_build(rep: &mut Reporter, dev: &Device) -> Option<WhittedGpuRenderer> {
    rep.begin(RT_BUILD);
    let guard = step(Some(Engine::RayTraced), "whitted_main", "");
    let started = Instant::now();
    let built = pollster::block_on(WhittedGpuRenderer::from_context_async(dev.ctx.clone()))
        .map_err(|error| error.to_string())
        .and_then(|renderer| dev.failure().map_or(Ok(renderer), Err));
    drop(guard);
    match built {
        Ok(renderer) => {
            rep.stage_ok("ray-traced/build", started);
            rep.end(RT_BUILD, true, "");
            Some(renderer)
        }
        Err(why) => {
            rep.stage_rejected("ray-traced/build", &why);
            rep.end(RT_BUILD, false, &first_line(&why));
            None
        }
    }
}

/// Uploads the tiny scene and traces one sample of it.
fn ray_picture(renderer: &mut WhittedGpuRenderer, dev: &Device) -> Result<(), String> {
    let scene = tiny_scene("Diamond", true)?;
    let prep = scene
        .whitted_prep()
        .map_err(|decline| decline.message().to_owned())?;
    let uploaded = renderer
        .prepare(&scene.ray_frame_scene(), scene.tools(), prep)
        .map_err(|error| error.to_string())?;
    let range = WhittedGpuRange {
        first_pixel: 0,
        pixels: TINY_WIDTH * TINY_HEIGHT,
        sample_offset: 0,
        spp: 1,
    };
    let limits = WhittedGpuTurnLimits {
        max_chunk_pixels: CHUNK_PIXELS,
        max_chunks: 2,
    };
    let traced = renderer.trace_turn(&uploaded, range, limits, &|| false);
    if let Some(why) = dev.failure() {
        return Err(why);
    }
    match traced {
        Ok(Some(values)) if sums_are_valid(&values) => Ok(()),
        Ok(Some(_)) => Err("the picture holds non-finite or negative sums".to_owned()),
        Ok(None) => Err("the trace was cancelled".to_owned()),
        Err(error) => Err(error.to_string()),
    }
}

/// The shader-cache group: create an empty cache and build with it, read its blob,
/// create a second cache from the blob and build again. In memory only, no folder.
fn cache_group(rep: &mut Reporter, class: Option<u32>) -> Result<(), Halt> {
    if Reporter::cancelled() {
        return Err(Halt::Cancelled);
    }
    rep.begin(CACHE);
    let dev = match Device::acquire() {
        Ok(dev) => dev,
        Err(why) => {
            rep.end(CACHE, false, &first_line(&why));
            return Ok(());
        }
    };
    let Some(cache) = compute::create_pipeline_cache(&dev.ctx.device) else {
        rep.line("probe cache not offered by this graphics card");
        rep.end(CACHE, true, "Not offered by this graphics card");
        return Ok(());
    };
    let Some(class) = class else {
        rep.end(CACHE, false, "No pass class for the small kernel");
        return Ok(());
    };
    let kernel = EwKernel::Finalize;
    let constants = material_class::pipeline_constants(class);
    match cache_create(rep, &dev, &cache, kernel, &constants) {
        Ok(()) => rep.count(CACHE, 1),
        Err(why) => {
            rep.end(CACHE, false, &first_line(&why));
            return Ok(());
        }
    }
    if Reporter::cancelled() {
        return Err(Halt::Cancelled);
    }
    let blob = cache_read(rep, &cache);
    rep.count(CACHE, 2);
    if Reporter::cancelled() {
        return Err(Halt::Cancelled);
    }
    match cache_reload(rep, &dev, blob.as_deref(), kernel, &constants) {
        Ok(()) => rep.end(CACHE, true, ""),
        Err(why) => rep.end(CACHE, false, &first_line(&why)),
    }
    Ok(())
}

/// Stage one: the small kernel, built through the empty cache.
fn cache_create(
    rep: &mut Reporter,
    dev: &Device,
    cache: &wgpu::PipelineCache,
    kernel: EwKernel,
    constants: &[(&str, f64)],
) -> Result<(), String> {
    let entry = kernel.entry_point();
    let guard = step(None, "cache-create", "");
    let started = Instant::now();
    let built = build(dev, entry, kernel.source(), entry, constants, Some(cache));
    drop(guard);
    match &built {
        Ok(()) => rep.stage_ok("shader-cache/create", started),
        Err(why) => rep.stage_rejected("shader-cache/create", why),
    }
    built
}

/// Stage two: the blob the driver handed back, and its size.
fn cache_read(rep: &mut Reporter, cache: &wgpu::PipelineCache) -> Option<Vec<u8>> {
    let guard = step(None, "cache-read", "");
    let blob = cache.get_data();
    drop(guard);
    match &blob {
        Some(bytes) => rep.line(&format!(
            "probe shader-cache/read blob {} bytes",
            bytes.len()
        )),
        None => rep.line("probe shader-cache/read the driver returned no blob"),
    }
    blob
}

/// Stage three: a second cache from the blob, with `fallback`, and the kernel built again.
fn cache_reload(
    rep: &mut Reporter,
    dev: &Device,
    blob: Option<&[u8]>,
    kernel: EwKernel,
    constants: &[(&str, f64)],
) -> Result<(), String> {
    let entry = kernel.entry_point();
    let guard = step(None, "cache-reload", "");
    let started = Instant::now();
    // SAFETY: the blob comes from `get_data` of a cache on this same device a moment ago;
    // `fallback: true` makes wgpu start an empty cache when the driver refuses it, and the
    // shader and pipeline validation stay on.
    let second = unsafe {
        dev.ctx
            .device
            .create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                label: Some("pleochroma probe cache from blob"),
                data: blob,
                fallback: true,
            })
    };
    let built = build(dev, entry, kernel.source(), entry, constants, Some(&second));
    drop(guard);
    match &built {
        Ok(()) => rep.stage_ok("shader-cache/reload", started),
        Err(why) => rep.stage_rejected("shader-cache/reload", why),
    }
    built
}
