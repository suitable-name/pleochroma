//! The tray effects and framing used throughout a tilt video.

use super::{DEFAULT_VIDEO_TRAY_REFLECTION, SceneSnapshot};
use pleochroma::{geometry::plane::GpuFacetPlane, optics::raytracer::DEFAULT_POSE};
use pleochroma_solid::preview::{
    StoneGeometryBuf,
    camera::{fit_distance_for_view, orbit_distance_bounds, planar_bounding_radius},
};

/// Which tray effects of the live render a tilt video draws: the "Stone Shadow" and "Tray
/// Reflection" switches of the Export Tilt Video section. Both off is the stone as designed on
/// the lit tray.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TiltTrayEffects {
    /// Draw the stone shadow (the live render's, which needs a studio light with a backdrop).
    pub stone_shadow: bool,
    /// Draw the tray reflection (the live render's strength, or
    /// [`DEFAULT_VIDEO_TRAY_REFLECTION`] when that is Off).
    pub tray_reflection: bool,
}

/// Sets the stone shadow and the tray reflection of `scene` to what a tilt video draws, the one
/// rule every video follows (the direct export and a queued job both build their scene with it).
///
/// An effect that is off is cleared. One that is on keeps the scene's own value; a Tray Reflection
/// the scene has none of takes [`DEFAULT_VIDEO_TRAY_REFLECTION`], and the stone shadow is switched
/// on whatever the live render held. Whether a lighting can show them at all (a studio light with
/// a backdrop) is the scene's own rule (`SceneSnapshot::stone_shadow_enabled`,
/// `effective_tray_reflection`). `set_tray_options` looks at the stone again.
pub fn apply_tray_effects(scene: &mut SceneSnapshot, effects: TiltTrayEffects) {
    let held = scene.tray.reflection();
    let reflection = if !effects.tray_reflection {
        0.0
    } else if held <= 0.0 || held.is_nan() {
        DEFAULT_VIDEO_TRAY_REFLECTION
    } else {
        held
    };
    scene.set_tray_options(effects.stone_shadow, reflection);
}

/// The scene every frame of a tilt video starts from: `scene` without the stone pose. A tilt video
/// shows the stone as designed, tipped about its own axes, so the Stone Pose is left out of
/// every frame. The stone shadow and the tray reflection are whatever the request's scene holds:
/// the video's "Stone Shadow" and "Tray Reflection" switches decided them when the request was
/// built ([`apply_tray_effects`]), and a queued job froze them in its scene.
///
/// The framing is the video's own too: the stone centred (no pan) at [`video_distance`] for a
/// `width` x `height` picture, whatever the viewport's zoom and pan were when the video
/// started. Only the viewport's roll is kept (the "Turn Stone 90°" turn is added to it).
pub(super) fn tilt_frame_scene(scene: &SceneSnapshot, width: u32, height: u32) -> SceneSnapshot {
    let mut scene = scene.clone();
    scene.clear_stone_pose();
    scene.camera_pan = [0.0, 0.0];
    scene.distance = video_distance(&scene.active_planes, width, height);
    scene
}

#[cfg(test)]
std::thread_local! {
    /// How many stones this thread has measured.
    static RADII_MEASURED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many stones [`stone_radius`] has measured on this thread.
#[cfg(test)]
#[must_use]
pub fn radii_measured() -> usize {
    RADII_MEASURED.with(std::cell::Cell::get)
}

/// The radius of the stone that `planes` close, `None` when they close no solid.
#[must_use]
pub fn stone_radius(planes: &[GpuFacetPlane]) -> Option<f64> {
    #[cfg(test)]
    RADII_MEASURED.with(|measured| measured.set(measured.get() + 1));
    planar_bounding_radius(&StoneGeometryBuf {
        planes: planes.to_vec(),
        ..StoneGeometryBuf::default()
    })
}

/// The camera distance of a tilt video of `width` x `height` pixels over a stone of `radius`;
/// the default pose's distance without one.
#[must_use]
pub fn distance_for(radius: Option<f64>, width: u32, height: u32) -> f32 {
    let aspect = width.max(1) as f32 / height.max(1) as f32;
    radius.map_or(DEFAULT_POSE.distance, |radius| {
        let (min, _) = orbit_distance_bounds(radius);
        fit_distance_for_view(radius, aspect).max(min)
    })
}

/// The camera distance of a tilt video of `width` x `height` pixels over the stone `planes`:
/// the viewport's Fit distance, which shows the whole bounding sphere of the stone with Fit's
/// margin, so the stone stays inside the picture whichever way the sweep tips it. It depends
/// on the stone and the picture only, never on the viewport's zoom. Planes that do not close a
/// solid fall back to the default pose's distance.
#[must_use]
pub fn video_distance(planes: &[GpuFacetPlane], width: u32, height: u32) -> f32 {
    distance_for(stone_radius(planes), width, height)
}
