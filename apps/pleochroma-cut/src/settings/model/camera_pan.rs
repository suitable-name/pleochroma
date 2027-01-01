//! `AppSettings::camera_pan`: where the stone sits in the picture, and the one rule every
//! loaded or saved pan passes through.
//!
//! The rule's one definition is `pleochroma_vault::model::design_lighting::values`'s
//! [`clamp_camera_pan`], shared with the browser app; this module re-exports it.

pub use pleochroma_vault::model::design_lighting::values::clamp_camera_pan;

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::optics::raytracer::MAX_CAMERA_PAN;

    /// A pan inside the limits is kept exactly, one beyond them is limited, and damage centres
    /// only the damaged component.
    #[test]
    fn the_pan_is_limited_per_component_and_damage_centres_it() {
        assert_eq!(clamp_camera_pan([0.0, 0.0]), [0.0, 0.0]);
        let inside = [0.3_f32, -0.75];
        assert_eq!(
            clamp_camera_pan(inside).map(f32::to_bits),
            inside.map(f32::to_bits)
        );
        assert_eq!(
            clamp_camera_pan([9.0, -9.0]),
            [MAX_CAMERA_PAN, -MAX_CAMERA_PAN]
        );
        assert_eq!(clamp_camera_pan([f32::NAN, 0.5]), [0.0, 0.5]);
        assert_eq!(clamp_camera_pan([0.25, f32::INFINITY]), [0.25, 0.0]);
    }
}
