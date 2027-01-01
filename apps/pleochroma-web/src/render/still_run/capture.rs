//! The frozen inputs of one still picture, read from the page: for Export PNG, for Add to
//! Queue and for a queued job's Update from View.

use pleochroma::renderer::{engine::EngineSpec, optical_overlay::OpticalPresentation};
use pleochroma_editor::optical_view::legend::check_legend_fits;
use pleochroma_web_core::{
    display::export_file_name,
    host::WorkerPool,
    render::clamp_export_spp,
    scene::{FinishSpec, MaterialInclusionsSpec, SceneSpec, library_physics_color, zoning_list_of},
    still_queue::record::{STILL_RECORD_VERSION, StillMap, StillOptical, StillScene},
    storage_keys::sha256_hex,
};

use crate::{
    app::Ctx,
    render::{live, live_ray},
};

/// What a still picture is asked to be.
#[derive(Debug, Clone, Copy)]
pub struct CaptureOptions {
    /// Picture width.
    pub width: u32,
    /// Picture height.
    pub height: u32,
    /// Samples per pixel, before the engine's and the export's limits.
    pub samples: u32,
    /// The engine.
    pub engine: EngineSpec,
    /// The export color space index.
    pub color_space: i32,
    /// Denoise before tone mapping (Path-Traced only).
    pub denoise: bool,
    /// The Optical Diagnostics to add (Path-Traced only).
    pub optical: Option<OpticalPresentation>,
}

/// A frozen still and the download's name for it.
pub struct Capture {
    /// The inputs. `spec.hdr_id` is the page's number of the map that lights the view now;
    /// the stored record has none ([`with_map`] names the map by its bytes).
    pub scene: StillScene,
    /// The download's file name.
    pub file_name: String,
}

/// The download name of a picture of `material`.
fn file_name(material: &str, width: u32, height: u32, samples: u32) -> String {
    // A clock reading, floored at zero (`from_secs_f64` takes a non-negative, finite value).
    let unix_seconds =
        std::time::Duration::from_secs_f64((crate::platform::epoch_ms() / 1000.0).max(0.0))
            .as_secs();
    export_file_name(material, width, height, samples, unix_seconds)
}

/// Whether any facet (or the girdle) of the scene is frosted, for the companion text.
fn finishes_frosted(finishes: &FinishSpec) -> bool {
    match finishes {
        FinishSpec::AllPolished => false,
        FinishSpec::FrostedGirdle => true,
        FinishSpec::PerFacet(list) => list.iter().any(|frosted| *frosted),
    }
}

/// What the optical diagnostics pass and its companion text read, frozen with the scene.
fn freeze_optical(ctx: &Ctx, live_spec: &SceneSpec, style: OpticalPresentation) -> StillOptical {
    let app = ctx.state.borrow();
    StillOptical {
        layers: style.layers,
        opacity: style.opacity,
        map_mode: style.map_mode,
        high_contrast: style.high_contrast,
        scintillation: style.scintillation,
        material_name: live_spec.material.name.clone(),
        lighting_preset: app.settings.lighting_preset().index(),
        light: live_spec.hdr_id.is_some().into(),
        head_shadow_deg: app.settings.head_shadow_deg,
        distance: live_spec.camera.distance,
        surfaces: finishes_frosted(&live_spec.finishes).into(),
        pose: [live_spec.camera.yaw, live_spec.camera.pitch],
    }
}

/// The open design's title, else its display name.
pub fn design_title(ctx: &Ctx) -> String {
    let app = ctx.state.borrow();
    app.design.as_ref().map_or_else(String::new, |design| {
        if design.metadata.title.is_empty() {
            design.display_name()
        } else {
            design.metadata.title.clone()
        }
    })
}

/// The view's scene as a still of `options`.
///
/// # Errors
///
/// Why the view cannot be rendered so: no solved stone, a material that resolves to nothing,
/// or a scene the Ray-Traced engine cannot draw.
pub fn capture(ctx: &Ctx, pool: &WorkerPool, options: &CaptureOptions) -> Result<Capture, String> {
    let engine = options.engine;
    let (live_spec, tools) = live::live_geometry(ctx, pool)
        .and_then(|(spec, tools)| live_ray::refuse(engine, &spec).map(|()| (spec, tools)))?;
    let (width, height) = (options.width, options.height);
    let samples = engine.target_samples(clamp_export_spp(options.samples));
    let optical = options
        .optical
        .filter(|_| !engine.is_ray())
        .map(|style| freeze_optical(ctx, &live_spec, style));
    // A picture that cannot hold the whole legend is refused before anything is rendered.
    if let Some(still) = &optical {
        check_legend_fits([width, height], still.presentation())?;
    }
    let file_name = file_name(&live_spec.material.name, width, height, samples);
    let spec = SceneSpec {
        width,
        height,
        ..live_spec
    };
    let scene = StillScene {
        version: STILL_RECORD_VERSION,
        design_title: design_title(ctx),
        spec,
        tools,
        engine,
        effects: live::effects::live_effects(ctx),
        samples,
        color_space: options.color_space,
        denoise: options.denoise && engine.denoises(),
        optical,
        map: None,
    };
    Ok(Capture { scene, file_name })
}

/// Names in `scene` the HDR map that lights it, and hands back its bytes; `None` for a scene
/// no map lights.
pub fn with_map(ctx: &Ctx, scene: &mut StillScene) -> Option<Vec<u8>> {
    scene.spec.hdr_id?;
    let app = ctx.state.borrow();
    let map = app.hdr.as_ref()?;
    scene.map = Some(StillMap {
        sha256: sha256_hex(&map.bytes),
        name: map.name.clone(),
    });
    Some(map.bytes.clone())
}

/// `scene` in the material `name`, and the download's name for it: the stone, the light and
/// the camera stay; the design's own material overrides do not apply to another material.
///
/// # Errors
///
/// The scene cannot be drawn in that material by its engine.
pub fn in_material(ctx: &Ctx, scene: &StillScene, name: &str) -> Result<Capture, String> {
    let mut scene = scene.clone();
    {
        let app = ctx.state.borrow();
        let material = &mut scene.spec.material;
        name.clone_into(&mut material.name);
        material.linked_design = None;
        material.custom_materials.clone_from(&app.custom_materials);
        material.custom_material_inclusions =
            MaterialInclusionsSpec::list_of(&app.custom_materials);
        material.custom_material_zoning = zoning_list_of(&app.custom_materials);
        material.physics_color = library_physics_color(&app.custom_records, name);
    }
    live_ray::refuse(scene.engine, &scene.spec)?;
    if let Some(optical) = scene.optical.as_mut() {
        name.clone_into(&mut optical.material_name);
    }
    let file_name = file_name(name, scene.spec.width, scene.spec.height, scene.samples);
    Ok(Capture { scene, file_name })
}
