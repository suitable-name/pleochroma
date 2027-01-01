//! The capture loop: every scene is rendered with the estimator it declares and written to its
//! `.f32` file.

use std::path::Path;

use glam::Vec3;
use pleochroma::optics::raytracer::Estimator;

use crate::{compare::write_f32_buffer, scenes::SceneBundle};

#[cfg(test)]
mod tests;

/// What the capture loop needs of a renderer.
pub trait SceneRenderer {
    /// Selects the estimator of the frames that follow.
    fn select_estimator(&mut self, estimator: Estimator);

    /// Renders `scene` into `accum`.
    ///
    /// # Errors
    ///
    /// The render error, or the reason the frames that ran are not what was asked for.
    fn accumulate(&mut self, scene: &SceneBundle, accum: &mut [Vec3]) -> Result<(), String>;
}

/// Renders each of `scenes` with its own estimator and writes its `.f32` file into `out_dir`.
///
/// # Errors
///
/// The first scene that does not render or whose file cannot be written; no later scene is
/// rendered then.
pub fn capture_scenes(
    scenes: &[SceneBundle],
    out_dir: &Path,
    renderer: &mut dyn SceneRenderer,
) -> Result<(), String> {
    for scene in scenes {
        println!(
            "Rendering {} ({}x{}, spp={}, max_bounces={})...",
            scene.name, scene.width, scene.height, scene.spp, scene.max_bounces
        );
        let num_pixels = (scene.width * scene.height) as usize;
        let mut accum = vec![Vec3::ZERO; num_pixels];

        renderer.select_estimator(scene.estimator);
        renderer
            .accumulate(scene, &mut accum)
            .map_err(|e| format!("error accumulating scene {}: {e}", scene.name))?;

        let out_f32_path = out_dir.join(format!("{}.f32", scene.name));
        write_f32_buffer(&out_f32_path, &accum)
            .map_err(|e| format!("failed to write {}: {e}", out_f32_path.display()))?;
    }
    Ok(())
}
