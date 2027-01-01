//! The light a picture is made under, as one value, and who is told when it changes.

use super::{RenderContext, scene_queries::JobLight};
use crate::settings::model::Backdrop;
use pleochroma::{
    optics::raytracer::{LightingPreset, surface::FacetingMachine},
    renderer::env_map::HdrOrientation,
};
use std::sync::Arc;

#[cfg(test)]
mod tests;

/// The light a picture is made under, cheap to compare: numbers as bits, shared data by its
/// pointer.
///
/// It holds what the context stores. The metered exposure and the resolved backdrop are worked
/// out from these.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightStamp {
    light_yaw: u32,
    light_pitch: u32,
    exposure: u32,
    surface_glare: u32,
    head_shadow_deg: u32,
    tray_reflection: u32,
    preset: LightingPreset,
    backdrop: Backdrop,
    stone_shadow: bool,
    job_light: Option<JobLight>,
    /// The address of the HDR map, zero without one. Only compare stamps while the map of each
    /// is alive.
    env_map: usize,
    /// How the HDR map is turned; `None` without one.
    hdr_orientation: Option<HdrOrientation>,
    machine: FacetingMachine,
    /// The addresses of the two lists of the physics color data.
    physics_colors: [usize; 2],
}

impl RenderContext {
    /// The light the context holds now.
    #[must_use]
    pub fn light_stamp(&self) -> LightStamp {
        let colors = self.physics_colors();
        LightStamp {
            light_yaw: self.light_yaw.to_bits(),
            light_pitch: self.light_pitch.to_bits(),
            exposure: self.exposure.to_bits(),
            surface_glare: self.surface_glare.to_bits(),
            head_shadow_deg: self.head_shadow_deg.to_bits(),
            tray_reflection: self.tray_reflection.to_bits(),
            preset: self.lighting_preset,
            backdrop: self.backdrop,
            stone_shadow: self.switches.stone_shadow,
            job_light: self.job_light,
            env_map: self
                .env_map
                .as_ref()
                .map_or(0, |map| Arc::as_ptr(map) as usize),
            hdr_orientation: self.env_map.is_some().then(|| self.hdr_orientation()),
            machine: self.faceting_machine,
            physics_colors: [
                Arc::as_ptr(&colors.recipes) as usize,
                Arc::as_ptr(&colors.emitters) as usize,
            ],
        }
    }
}

/// Who is told that an edit of the context changed the light.
///
/// Called while the context is locked: the listener may only post to the event loop.
#[derive(Default)]
pub struct LightWatch(Option<Box<dyn Fn() + Send>>);

impl LightWatch {
    /// Sets the one listener.
    pub fn set(&mut self, tell: impl Fn() + Send + 'static) {
        self.0 = Some(Box::new(tell));
    }

    /// Tells the listener, if there is one.
    pub(super) fn tell(&self) {
        if let Some(tell) = &self.0 {
            tell();
        }
    }
}
