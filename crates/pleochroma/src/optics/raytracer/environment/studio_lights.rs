//! The lights of a Studio environment, built once per frame and carried to every lookup.
//!
//! A Studio escape needs the rig of the light pose ([`StudioRig`]: key, fill and ring
//! directions) and the cosine pair of the observer head shadow. Both depend only on the pose
//! and the head-shadow size of the [`EnvironmentSource`], so the owner of a frame builds them
//! once ([`EnvironmentSource::studio_lights`]) and hands them to every trace and lookup, the way
//! it hands them the plane table and the zone kernels. A trace that is given none builds them
//! once for itself.

use super::{EnvironmentSource, head_shadow_cosines};
use crate::optics::studio_rig::StudioRig;

#[cfg(test)]
thread_local! {
    /// How many times this thread built [`StudioLights`] (tests count them to prove a trace or
    /// a frame builds them once, not once per bounce or lookup).
    static STUDIO_LIGHTS_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The rig and the head-shadow cosine pair of one Studio light pose.
///
/// The pose and its derived rig stay together.
///
/// ```
/// use pleochroma::optics::raytracer::environment::StudioLights;
/// let lights = StudioLights::new(0.7, 0.9, 11.0);
/// assert_eq!(lights.head_shadow().len(), 2);
/// ```
///
/// ```compile_fail,E0616
/// use pleochroma::optics::raytracer::environment::StudioLights;
/// let mut lights = StudioLights::new(0.7, 0.9, 11.0);
/// lights.head_shadow = [0.0, 0.0];
/// ```
#[derive(Clone, Copy, Debug)]
pub struct StudioLights {
    /// The rig of the pose.
    rig: StudioRig,
    /// The `[outer, inner]` cosines of the observer head shadow.
    head_shadow: [f32; 2],
    /// The bits of `light_yaw`, `light_pitch` and `head_shadow_deg` these were built from.
    source: [u32; 3],
}

impl StudioLights {
    /// Builds the rig of `(light_yaw, light_pitch)` and the head-shadow pair of
    /// `head_shadow_deg`.
    #[must_use]
    pub fn new(light_yaw: f32, light_pitch: f32, head_shadow_deg: f32) -> Self {
        #[cfg(test)]
        STUDIO_LIGHTS_BUILDS.with(|count| count.set(count.get() + 1));
        Self {
            rig: StudioRig::new(light_yaw, light_pitch),
            head_shadow: head_shadow_cosines(head_shadow_deg),
            source: [
                light_yaw.to_bits(),
                light_pitch.to_bits(),
                head_shadow_deg.to_bits(),
            ],
        }
    }

    /// The rig of the prepared light pose.
    #[must_use]
    pub const fn rig(&self) -> &StudioRig {
        &self.rig
    }

    /// The `[outer, inner]` cosines of the observer head shadow.
    #[must_use]
    pub const fn head_shadow(&self) -> [f32; 2] {
        self.head_shadow
    }

    /// Whether these lights were built from exactly the pose and head-shadow size of
    /// `environment`. `false` for an HDR map.
    #[must_use]
    pub fn is_for(&self, environment: &EnvironmentSource<'_>) -> bool {
        match *environment {
            EnvironmentSource::Studio {
                light_yaw,
                light_pitch,
                head_shadow_deg,
                ..
            } => {
                self.source
                    == [
                        light_yaw.to_bits(),
                        light_pitch.to_bits(),
                        head_shadow_deg.to_bits(),
                    ]
            }
            EnvironmentSource::HdrMap { .. } => false,
        }
    }

    /// How many [`StudioLights`] this thread has built (test instrumentation).
    #[cfg(test)]
    pub(crate) fn builds() -> usize {
        STUDIO_LIGHTS_BUILDS.with(std::cell::Cell::get)
    }
}

impl EnvironmentSource<'_> {
    /// The [`StudioLights`] of a Studio environment, `None` for an HDR map. Build them once per
    /// frame and carry them (`TraceRequest::with_studio_lights`).
    #[must_use]
    pub fn studio_lights(&self) -> Option<StudioLights> {
        match *self {
            Self::Studio {
                light_yaw,
                light_pitch,
                head_shadow_deg,
                ..
            } => Some(StudioLights::new(light_yaw, light_pitch, head_shadow_deg)),
            Self::HdrMap { .. } => None,
        }
    }
}
