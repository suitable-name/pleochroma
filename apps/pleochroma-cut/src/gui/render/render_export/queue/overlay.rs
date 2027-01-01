//! The overlay of a saved lighting on a captured scene, and the framing of a whole stone.

use super::super::stone_measures::StoneMeasures;
use crate::{
    bridge::export_thread::{SceneSnapshot, StoneLook, TrayOptions},
    gui::render::stone_pose::product_shot,
    settings::{
        LightingPreset as SavedLightingPreset,
        model::{LightingValues, PITCH_RANGE_RAD},
    },
};
use pleochroma::{
    optics::raytracer::camera::FACE_UP_PITCH, render_setup::StonePose,
    renderer::env_map::HdrOrientation,
};
use pleochroma_solid::preview::camera::{Framing, FreeBand};

/// The camera distance that shows the whole stone in a picture of `aspect` (width over height),
/// as Fit does.
///
/// `radius` is that of [`StoneMeasures`], `None` for planes that bound no stone. It measures
/// nothing itself.
#[must_use]
pub(in crate::gui) fn framed_distance(radius: Option<f64>, aspect: f32) -> Option<f32> {
    Some(Framing::of(radius?, FreeBand::new(aspect, 1.0, 0.0, 0.0)).distance)
}

/// `scene` under the lighting `values`: the whole look without its camera.
///
/// - The light, exposure, rig, glare, backdrop, head shadow, Stone Shadow and Tray Reflection
///   are always overlaid.
/// - An HDR map the values name is decoded later; the scene is laid out for it, with the
///   values' own rotation (yaw and "turns with the camera"), so it holds no map yet and a picture
///   is never lit by another environment. Values without a map clear the scene's map, as the
///   live apply does.
///
/// `look`: whether the stone closes, when it was measured before; `None` looks at the stone.
#[must_use]
pub(in crate::gui) fn light_scene(
    mut scene: SceneSnapshot,
    values: &LightingValues,
    look: Option<StoneLook>,
) -> SceneSnapshot {
    let names_a_map = values.env_map_path.is_some();
    scene.light_yaw = values.light_yaw_deg.to_radians();
    scene.light_pitch = values
        .light_pitch_deg
        .to_radians()
        .clamp(PITCH_RANGE_RAD.0, PITCH_RANGE_RAD.1);
    scene.lighting_preset =
        crate::gui::optics::offered_lighting::offered_from_label(&values.lighting_rig);
    // A saved lighting is a complete look: its glare, backdrop, head shadow, Stone Shadow and
    // Tray Reflection come with it.
    scene.surface_glare = values.surface_glare;
    // Resolved at the saved lighting's own preset and pose (set just above), never the
    // base capture's: the tray's brightness follows the rig that lights it.
    scene.backdrop =
        values
            .backdrop
            .resolve(scene.lighting_preset, scene.light_yaw, scene.light_pitch);
    scene.head_shadow_deg = values.head_shadow_deg;
    if let Some(look) = look {
        scene.tray = TrayOptions::seen(values.stone_shadow, values.tray_reflection, look);
    } else {
        scene.set_tray_options(values.stone_shadow, values.tray_reflection);
    }
    scene.env_map = None;
    scene.hdr_orientation = if names_a_map {
        // The turn belongs to the map, as in the live apply: the saved turn comes with the
        // map it loads.
        HdrOrientation {
            yaw: values.env_map_yaw_deg.to_radians(),
            follows_camera: values.env_map_follows_camera,
        }
    } else {
        // No map saved means no map: the rig comes back, as when the lighting is applied live.
        HdrOrientation::default()
    };
    // Metered for the saved lighting's own rig and pose, as `RenderContext::effective_exposure`
    // meters the live view; an HDR map keeps the plain exposure.
    scene.exposure = if names_a_map {
        values.exposure
    } else {
        pleochroma::optics::raytracer::metered_exposure(
            values.exposure,
            scene.lighting_preset,
            scene.light_yaw,
            scene.light_pitch,
        )
    };
    scene
}

/// Overlays a saved preset's light, camera and HDR-map fields onto a cloned base capture. The
/// rules are those of the live apply in `gui::render::lighting_presets`:
///
/// - The lighting is that of [`light_scene`]. Fields a preset lacks take their serde defaults
///   (`LightingValues`). A map it names is decoded right before the picture renders and comes
///   with the job ([`super::super::preset_maps`]).
/// - The camera pose is overlaid only when the preset carries one (`camera_yaw`/`camera_pitch`
///   both `Some`), with its roll, pan and Stone Pose (an older pose is unrolled, centred and
///   stands the stone as designed). `None` leaves the base capture's camera alone, pan and
///   Stone Pose included (see `settings::model::LightingPreset`).
/// - A built-in view (the Grading tray) is framed to the stone like Fit, for the picture's own
///   `aspect` ([`framed_distance`]); its stored distance suits one stone only. A view the cutter
///   saved keeps its own.
///
/// Material and geometry are never touched: a preset is a view, so every fanned-out render
/// shares the material and geometry of the base capture.
///
/// - A preset with `product_shot` (the built-in "Presentation") then lays the stone out like the
///   Product Shot button, for this scene's design and a picture of `aspect` (width over height):
///   the stone faces the camera on the tray, the camera drops to the product-shot elevation, and
///   the distance and pan place the stone. A stone that closes no solid keeps its pose and camera.
///
/// `mesh_bounding_radius` is the live figure the live apply and the orbit camera clamp `distance`
/// against. The caller reads it once before the fan-out starts. `measures` holds what a built-in
/// view, a product shot and the tray need of the stone, so that nothing is measured here.
#[must_use]
pub(in crate::gui::render::render_export) fn apply_preset_to_scene(
    mut scene: SceneSnapshot,
    preset: &SavedLightingPreset,
    mesh_bounding_radius: f64,
    aspect: f32,
    measures: &StoneMeasures,
) -> SceneSnapshot {
    // The scene fields as the one shared `LightingValues`, each limited the way the live
    // controls limit it, exactly as the live apply reads them.
    let values = preset.values().sanitised();
    scene = light_scene(scene, &values, measures.look);
    // The distance comes with a recorded camera pose only, matching `lighting_presets`'
    // own live-apply: a lighting-only preset keeps the base capture's zoom.
    if let Some(distance) = values.camera_distance {
        let (min_distance, max_distance) =
            crate::gui::render::camera_lighting::orbit_distance_bounds(mesh_bounding_radius);
        scene.distance = distance.clamp(min_distance, max_distance);
        // The Grading tray's stored distance suits one stone: it is framed to this one, as the
        // live apply does (`fit_view::fit_distance`, not clamped to the zoom range).
        if preset.flags.built_in
            && let Some(framed) = framed_distance(measures.radius, aspect)
        {
            scene.distance = framed;
        }
    }

    if let Some((yaw, pitch, roll)) = values.camera_pose() {
        scene.yaw = yaw;
        scene.pitch = pitch.clamp(-FACE_UP_PITCH, FACE_UP_PITCH);
        scene.camera_roll = roll;
    }
    if let Some(pan) = values.pose_pan() {
        scene.camera_pan = pan;
    }
    if let Some(pose) = values.pose_stone_pose() {
        scene.stone_pose = StonePose::from_array(pose);
    }
    // After the pose and the camera of the rules above, as the live apply does: the product
    // shot is the last word on where the stone stands and how it is framed.
    if preset.flags.product_shot
        && let Some(shot) = product_shot(
            &measures.corners,
            scene.yaw,
            scene.stone_pose.spin_deg,
            aspect,
        )
    {
        scene.stone_pose = shot.pose;
        scene.yaw = shot.yaw;
        scene.pitch = shot.pitch;
        scene.camera_roll = shot.roll;
        scene.distance = shot.distance;
        scene.camera_pan = shot.pan;
    }

    scene
}
