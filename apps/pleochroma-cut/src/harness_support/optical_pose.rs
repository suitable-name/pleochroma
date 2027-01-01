//! Read-only evidence of the final Ray-Traced pass shown by the desktop viewport.

use super::{REGISTERED, verdicts::accepted_live_frame};
use crate::bridge::render_thread::{PlanesOwner, RenderContext};
use pleochroma::optics::raytracer::LightingPreset;
use std::sync::Weak;

/// The actual inputs of the completed pass. The worker keeps at most one per viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpticalPass {
    /// Scene generation consumed by the worker.
    pub scene: u64,
    /// Number of local samples committed to the picture after this pass.
    pub samples: u32,
    /// The local-only CPU route was requested and completed by the Ray-Traced engine.
    pub local_cpu_ray: bool,
    /// Logical render size in pixels, independent of the window size and scaling.
    pub size: (u32, u32),
    /// Yaw and pitch of the traced camera, in radians.
    pub angles: [f32; 2],
    /// Vertical field of view of the engine camera, in degrees.
    pub field_of_view: f32,
    /// Whether this pass split its rays by wavelength.
    pub fire: bool,
    /// Camera distance, roll and effective image-plane pan (including fit).
    pub framing: [f32; 4],
    /// Yaw and pitch of the rig's own lights.
    pub light_angles: [f32; 2],
    /// The rig, emitted tray radiance and metered exposure in the engine's environment.
    pub studio: Option<(LightingPreset, f32, f32)>,
    /// The axis of the engine environment and that handed to instant lighting, respectively.
    pub axes: [[f32; 3]; 2],
}

impl OpticalPass {
    /// Checks that the complete pass is the one the viewport is now displaying.
    #[must_use]
    pub const fn shows(self, current: u64, shown: u64, scene: u64, samples: u32) -> bool {
        current == self.scene && shown == self.scene && scene == self.scene && self.samples == samples
    }
}

/// Reads the pass shown by the current window and its presentation number. UI thread only.
#[must_use]
pub fn displayed_optical_pass() -> Option<(OpticalPass, usize)> {
    let frame = accepted_live_frame().filter(|frame| frame.finished())?;
    let render_ctx = REGISTERED.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|registered| registered.render_ctx.as_ref())
            .and_then(Weak::upgrade)
    })?;
    let mut ctx = RenderContext::lock(&render_ctx);
    if !matches!(ctx.planes_owner, PlanesOwner::Editor { .. }) {
        return None;
    }
    let pass = ctx.optical_pass?;
    let (current, shown) = ctx.picture_scenes();
    drop(ctx);
    pass.shows(current, shown, frame.scene, frame.samples)
        .then_some((pass, frame.frame))
}

#[cfg(test)]
mod tests {
    use super::{LightingPreset, OpticalPass};

    #[test]
    fn the_receipt_requires_one_current_frame_with_its_committed_sample_count() {
        let captured = OpticalPass {
            scene: 71,
            samples: 4,
            local_cpu_ray: true,
            size: (640, 480),
            angles: [0.0, std::f32::consts::FRAC_PI_2],
            field_of_view: 42.0,
            fire: false,
            framing: [5.0, 0.0, 0.0, 0.0],
            light_angles: [0.85, 0.95],
            studio: Some((LightingPreset::IsoHemisphere, 0.0, 1.0)),
            axes: [[0.0, 1.0, 0.0]; 2],
        };
        assert!(captured.shows(71, 71, 71, 4));
        for (current, shown, frame, samples) in [
            (72, 71, 71, 4),
            (71, 70, 71, 4),
            (71, 71, 70, 4),
            (71, 71, 71, 3),
            (71, 71, 71, 5),
        ] {
            assert!(!captured.shows(current, shown, frame, samples));
        }
    }
}
