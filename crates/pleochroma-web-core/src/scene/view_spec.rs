//! The camera and the studio lighting of a scene.

use super::DEFAULT_SURFACE_GLARE;
use pleochroma::{
    optics::raytracer::{Camera, CameraError, DEFAULT_FOV_DEG, EnvironmentSource, LightingPreset},
    render_setup::Backdrop,
    renderer::env_map::{EnvRotation, HdrOrientation},
};
use serde::{Deserialize, Serialize};

/// The orbit camera (the field of view is fixed at [`DEFAULT_FOV_DEG`], like the
/// desktop's).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CameraSpec {
    /// Orbit yaw in radians.
    pub yaw: f32,
    /// Orbit pitch in radians.
    pub pitch: f32,
    /// Distance from the origin.
    pub distance: f32,
}

impl CameraSpec {
    /// The render camera this spec describes:
    /// `Camera::new(yaw, pitch, distance, DEFAULT_FOV_DEG)`.
    ///
    /// # Errors
    ///
    /// [`CameraError`] when the angles are not finite or the distance is not positive.
    pub fn camera(self) -> Result<Camera, CameraError> {
        Camera::new(self.yaw, self.pitch, self.distance, DEFAULT_FOV_DEG)
    }
}

/// Studio lighting: preset, exposure, light direction and backdrop.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LightingSpec {
    /// `LightingPreset::index` (0-14; see `LightingPreset::ALL`).
    pub preset_index: i32,
    /// Exposure multiplier.
    pub exposure: f32,
    /// Light yaw in radians (used by the presets that have a movable light).
    pub light_yaw: f32,
    /// Light pitch in radians.
    pub light_pitch: f32,
    /// `render_setup::Backdrop::index` (0 as lit, 1 grey, 2 white, 3 black).
    pub backdrop_index: i32,
    /// Head-shadow radius in degrees of the lit presets (`0.0` off, default `16.0`,
    /// `EnvironmentSource::Studio::head_shadow_deg`); appended in protocol v11.
    pub head_shadow_deg: f32,
    /// The cross-polarised scale of the first surface reflection (`1.0` unscaled, `0.0` only
    /// light that entered the stone; `EnvironmentSource::Studio::surface_glare`, clamped to
    /// `0.0..=1.0` by `with_surface_glare`). Ignored for an HDR environment; appended in
    /// protocol v17.
    pub surface_glare: f32,
    /// The HDR map's turn about the vertical axis in degrees (`0.0`, the default, is the map
    /// as it was loaded). Ignored for a studio rig; appended in protocol v32.
    pub hdr_yaw_deg: f32,
    /// Whether the HDR map also turns with the camera's yaw, which keeps the map fixed
    /// relative to the camera: orbiting then turns the stone under a fixed room. Ignored for
    /// a studio rig; appended in protocol v32.
    pub hdr_follows_camera: bool,
}

impl LightingSpec {
    /// Builds a spec from typed values, with the surface glare unscaled (`1.0`); see
    /// [`Self::with_surface_glare`].
    #[must_use]
    pub const fn new(
        preset: LightingPreset,
        exposure: f32,
        light_yaw: f32,
        light_pitch: f32,
        backdrop: Backdrop,
        head_shadow_deg: f32,
    ) -> Self {
        Self {
            preset_index: preset.index(),
            exposure,
            light_yaw,
            light_pitch,
            backdrop_index: backdrop.index(),
            head_shadow_deg,
            surface_glare: DEFAULT_SURFACE_GLARE,
            hdr_yaw_deg: 0.0,
            hdr_follows_camera: false,
        }
    }

    /// This spec with `surface_glare` as its glare scale (clamped to `0.0..=1.0` when the
    /// environment is built, so a spec never carries a value the tracer would reject).
    #[must_use]
    pub const fn with_surface_glare(mut self, surface_glare: f32) -> Self {
        self.surface_glare = surface_glare;
        self
    }

    /// This spec with the HDR map turned by `yaw_deg` degrees, and turning with the camera
    /// as well when `follows_camera` (both are ignored for a studio rig).
    #[must_use]
    pub const fn with_hdr_turn(mut self, yaw_deg: f32, follows_camera: bool) -> Self {
        self.hdr_yaw_deg = yaw_deg;
        self.hdr_follows_camera = follows_camera;
        self
    }

    /// The HDR map's orientation as the renderer takes it: the yaw in radians, wrapped into
    /// one turn (a non-finite yaw reads as no turn).
    #[must_use]
    pub fn hdr_orientation(&self) -> HdrOrientation {
        HdrOrientation {
            yaw: self.hdr_yaw_deg.to_radians(),
            follows_camera: self.hdr_follows_camera,
        }
        .sanitized()
    }

    /// The HDR map's total yaw in radians for a camera at `camera_yaw`: the map's own turn,
    /// plus the camera's yaw when the map follows the camera.
    #[must_use]
    pub fn hdr_yaw_for(&self, camera_yaw: f32) -> f32 {
        let orientation = self.hdr_orientation();
        let follow = if orientation.follows_camera {
            camera_yaw
        } else {
            0.0
        };
        orientation.yaw + follow
    }

    /// The rotation the HDR map is rendered with for a camera at `camera_yaw`
    /// (`HdrOrientation::rotation_for` on [`Self::hdr_orientation`]).
    #[must_use]
    pub fn hdr_rotation_for(&self, camera_yaw: f32) -> EnvRotation {
        EnvRotation::from_yaw(self.hdr_yaw_for(camera_yaw))
    }

    /// The preset (out-of-range indices fall back like `LightingPreset::from_index`).
    #[must_use]
    pub const fn preset(&self) -> LightingPreset {
        LightingPreset::from_index(self.preset_index)
    }

    /// The backdrop (out-of-range indices fall back like `Backdrop::from_index`).
    #[must_use]
    pub const fn backdrop(&self) -> Backdrop {
        Backdrop::from_index(self.backdrop_index)
    }

    /// The exposure the studio rig renders with: [`Self::exposure`] (the compensation) on top
    /// of the rig's incident-light meter at the light pose, as the desktop meters its live
    /// view (`pleochroma::optics::raytracer::metered_exposure`).
    #[must_use]
    pub fn metered_exposure(&self) -> f32 {
        pleochroma::optics::raytracer::metered_exposure(
            self.exposure,
            self.preset(),
            self.light_yaw,
            self.light_pitch,
        )
    }

    /// The analytic studio environment the desktop builds for these settings (the
    /// render thread's order: backdrop, surface glare, head shadow), at the metered exposure.
    ///
    /// It is the light with its zenith over the table. A frame's light is this one turned for
    /// the frame's camera, which [`super::OwnedScene::build`] does.
    #[must_use]
    pub fn studio_environment(&self) -> EnvironmentSource<'static> {
        self.preset()
            .studio(self.metered_exposure(), self.light_yaw, self.light_pitch)
            .with_backdrop(
                self.backdrop()
                    .resolve(self.preset(), self.light_yaw, self.light_pitch),
            )
            .with_surface_glare(self.surface_glare)
            .with_head_shadow(self.head_shadow_deg)
    }
}
