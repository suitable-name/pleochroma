//! Filename preview helpers shared by direct and queued video exports.
use super::{
    Arc, MainWindow, Mutex, RenderContext, SceneSnapshot, TemplateContext, VideoSettings,
    axes_label,
    frames::{distance_for, stone_radius},
    template,
};
use crate::{
    bridge::{remote::hdr_asset, render_thread::DesignNames},
    gui::render::render_export::wiring::design_naming,
};
use pleochroma::{
    geometry::plane::GpuFacetPlane, optics::raytracer::LightingPreset,
    renderer::env_map::EnvironmentMap,
};
use pleochroma_render_jobs::names::lighting_name;
use std::{cell::RefCell, sync::PoisonError};

/// The radius of the stone measured last, and the planes it was measured for.
pub(super) type KeptRadius = RefCell<Option<(Arc<Vec<GpuFacetPlane>>, Option<f64>)>>;

/// What a folder name can say about the scene.
pub(super) struct NamedScene {
    /// The name of the traced material.
    pub(super) material: String,
    /// What lights the picture, in words.
    pub(super) lighting: String,
    /// The view's yaw, in radians.
    pub(super) yaw: f32,
    /// The view's pitch, in radians.
    pub(super) pitch: f32,
    /// The exposure the picture renders with.
    pub(super) exposure: f32,
    /// The facet planes of the stone.
    pub(super) planes: Arc<Vec<GpuFacetPlane>>,
}

impl NamedScene {
    /// The scene of `ctx`, `None` when its material is refused or found nowhere. It copies no
    /// plane.
    pub(super) fn of_context(ctx: &RenderContext) -> Option<Self> {
        if ctx.material_unresolved.is_some() {
            return None;
        }
        Some(Self {
            material: ctx.base_material()?.name.clone(),
            lighting: lighting_of(ctx.lighting_preset, ctx.env_map.as_ref()),
            yaw: ctx.yaw,
            pitch: ctx.pitch,
            exposure: ctx.effective_exposure(),
            planes: Arc::clone(&ctx.active_planes),
        })
    }

    /// The scene a video renders.
    pub(super) fn of_snapshot(scene: &SceneSnapshot) -> Self {
        Self {
            material: scene.material.name.clone(),
            lighting: lighting_of(scene.lighting_preset, scene.env_map.as_ref()),
            yaw: scene.yaw,
            pitch: scene.pitch,
            exposure: scene.exposure,
            planes: Arc::new(scene.active_planes.clone()),
        }
    }
}

/// The words for what lights a picture: the file of its HDR map, else its rig.
fn lighting_of(preset: LightingPreset, map: Option<&Arc<EnvironmentMap>>) -> String {
    lighting_name(preset.label(), hdr_asset::file_path(map).as_deref())
}

/// The `{distance}` of a name in `raw_template`: the video's camera distance, or 0 when the
/// template cannot print it. `radius` is asked only when it can.
pub(super) fn named_distance(
    raw_template: &str,
    (width, height): (u32, u32),
    radius: impl FnOnce() -> Option<f64>,
) -> f32 {
    if raw_template.contains("{distance}") {
        distance_for(radius(), width, height)
    } else {
        0.0
    }
}

/// The radius of the stone of `planes`, measured only when `kept` holds that of other planes.
fn kept_stone_radius(kept: &KeptRadius, planes: &Arc<Vec<GpuFacetPlane>>) -> Option<f64> {
    let mut kept = kept.borrow_mut();
    if let Some((measured, radius)) = kept.as_ref()
        && Arc::ptr_eq(measured, planes)
    {
        return *radius;
    }
    let radius = stone_radius(planes);
    *kept = Some((Arc::clone(planes), radius));
    radius
}

/// Builds the `TemplateContext`/`VideoTemplateExtras` pair from a design, its material, the scene
/// and the settings. Both the real export (`build_request`) and the dialog's live "Resolves to"
/// preview (via `live_template_context`) use it, so they always agree. Plain arguments keep it
/// testable without a live `MainWindow`.
pub(super) fn build_video_template_context(
    names: &DesignNames,
    scene: &NamedScene,
    settings: &VideoSettings,
    distance: f32,
) -> (TemplateContext, template::VideoTemplateExtras) {
    let ctx = TemplateContext {
        design: names.title.clone(),
        designer: names.designer.clone(),
        shape: names.shape.clone(),
        material: scene.material.clone(),
        ri: names.ri.clone(),
        width: settings.width,
        height: settings.height,
        spp: settings.samples_per_pixel,
        bounces: settings.max_bounces,
        colorspace: settings.color_space.label().to_string(),
        preset: String::new(),
        lighting: scene.lighting.clone(),
        yaw_deg: scene.yaw.to_degrees(),
        pitch_deg: scene.pitch.to_degrees(),
        // The distance the video renders with, not the viewport's zoom ([`named_distance`]).
        distance,
        exposure: scene.exposure,
    };
    let extras = template::VideoTemplateExtras {
        axis_label: axes_label(&settings.axes),
        fps: settings.fps,
        step_deg: settings.sweep.step.degrees(),
        start_deg: settings.sweep.start_deg,
        end_deg: settings.sweep.end_deg,
        total_frames: settings.total_frames,
    };
    (ctx, extras)
}

/// Wiring layer for [`build_video_template_context`]: reads the names of the stone in the
/// picture (`design_naming`), the current scene/material ([`NamedScene::of_context`]), and
/// the video export's own current settings ([`VideoSettings::from_model`]) straight off the
/// live UI, for the dialog's "Resolves to" preview. `axis_index` travels as a plain
/// argument rather than being read off `TiltVideoExportModel` because the dialog's
/// `selected_axis_index` is Slint-local state that Rust never otherwise sees (see
/// `performance_graph_dialog.slint`'s own doc comment on that property); it names the
/// video's axis only while no axis chip is chosen (`selected_axes`).
///
/// `raw_template` says whether the distance is needed, and `kept` keeps the stone's radius
/// between two names.
///
/// `None` when the step field holds no step: such a video has no name.
pub(super) fn live_template_context(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    axis_index: i32,
    raw_template: &str,
    kept: &KeptRadius,
) -> Option<(TemplateContext, template::VideoTemplateExtras)> {
    let video = VideoSettings::from_model(ui, axis_index).ok()?;
    // A plain lock: this only reads. It is free again before `design_naming` takes it.
    let scene = NamedScene::of_context(&render_ctx.lock().unwrap_or_else(PoisonError::into_inner));
    // A refused or unknown material has no real name to preview, so the fixed sample is shown
    // instead; the export start (`build_request`) refuses for real.
    let Some(scene) = scene else {
        return Some((sample_template_context(), sample_template_extras()));
    };
    let distance = named_distance(raw_template, (video.width, video.height), || {
        kept_stone_radius(kept, &scene.planes)
    });

    Some(build_video_template_context(
        &design_naming(ui, render_ctx),
        &scene,
        &video,
        distance,
    ))
}

/// A fixed example `TemplateContext`, for the dialog's live "Resolves to" preview when
/// no live window is reachable to read the current design/settings from (e.g. mid
/// teardown) -- the same fallback shape `ExportModel.preview_filename_template` uses.
pub(super) fn sample_template_context() -> TemplateContext {
    TemplateContext {
        design: "Sample Design".to_string(),
        designer: "Sample Designer".to_string(),
        shape: "Round".to_string(),
        material: "Diamond".to_string(),
        ri: "2.42".to_string(),
        width: 1920,
        height: 1080,
        spp: 64,
        bounces: 12,
        colorspace: "sRGB".to_string(),
        preset: String::new(),
        lighting: "Gem Studio Ring Lights".to_string(),
        yaw_deg: 45.0,
        pitch_deg: 30.0,
        distance: 2.4,
        exposure: 1.0,
    }
}

pub(super) fn sample_template_extras() -> template::VideoTemplateExtras {
    template::VideoTemplateExtras {
        axis_label: "0".to_string(),
        fps: 30,
        step_deg: 1.0,
        start_deg: -90.0,
        end_deg: 90.0,
        total_frames: 181,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The scene of the window and the scene of a video name the same things.
    #[test]
    fn the_name_of_a_scene_is_read_without_a_capture() {
        let context = RenderContext::default();
        let live = NamedScene::of_context(&context).expect("Diamond resolves");
        let snapshot = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
            .expect("Diamond resolves");
        let video = NamedScene::of_snapshot(&snapshot);

        assert_eq!(live.material, "Diamond");
        assert_eq!(video.material, "Diamond");
        assert_eq!(live.lighting, LightingPreset::RingLights.label());
        assert_eq!(video.lighting, live.lighting);
        assert_eq!(live.yaw.to_bits(), video.yaw.to_bits());
        assert_eq!(live.pitch.to_bits(), video.pitch.to_bits());
        assert_eq!(live.exposure.to_bits(), video.exposure.to_bits());
        assert!(Arc::ptr_eq(&live.planes, &context.active_planes));

        let refused = RenderContext {
            material_unresolved: Some("x".into()),
            ..RenderContext::default()
        };
        assert!(NamedScene::of_context(&refused).is_none());
        let unknown = RenderContext {
            material_name: "No Such Stone".into(),
            ..RenderContext::default()
        };
        assert!(NamedScene::of_context(&unknown).is_none());
    }
}
