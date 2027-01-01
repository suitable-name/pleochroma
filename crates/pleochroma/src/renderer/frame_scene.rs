//! [`FrameScene`]: the scene a frame tracer renders, independent of which backend traces it.
//!
//! Compiled without the `gpu` feature because the wasm-safe CPU tracer in [`super::cpu_frame`]
//! uses this struct in that build. The GPU path reaches it as the alias `GpuFrameScene`
//! (`renderer::gpu::frame`), so existing construction and import sites keep working.

use crate::{
    geometry::{GpuFacetPlane, tool::ToolPrimitive},
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, FacetFinish, surface::SurfaceScene},
    },
};

pub use super::scene_admission::SceneError;

/// Everything the frame tracer needs to render a frame, GPU or CPU.
///
/// Bundled so a caller assembles the scene once rather than per chunk (the GPU side)
/// or per worker (the CPU side).
#[derive(Clone, Copy)]
pub struct FrameScene<'a> {
    /// Camera the frame is rendered from.
    pub camera: &'a Camera,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Facet planes of the stone.
    pub planes: &'a [GpuFacetPlane],
    /// Per-plane finish, indexed in step with `planes`. A shorter slice is padded with
    /// [`FacetFinish::default`], matching [`crate::renderer::buffers::encode_facet_finishes`].
    pub facet_finishes: &'a [FacetFinish],
    /// Gem material.
    pub material: &'a GemMaterial,
    /// Maximum number of internal bounces per path.
    pub max_bounces: u32,
    /// Lighting environment.
    pub environment: EnvironmentSource<'a>,
}

impl FrameScene<'_> {
    /// The same scene with its lighting turned for its own camera
    /// ([`EnvironmentSource::for_viewer`]).
    ///
    /// The camera and the lighting of one frame then come from one scene. Preparations are
    /// built from the returned scene, and the same scene is handed to the tracer.
    #[must_use]
    pub fn lit_for_viewer(mut self) -> Self {
        self.environment = self.environment.for_viewer(self.camera.forward);
        self
    }

    /// Validates shared frame, camera, geometry and material invariants.
    ///
    /// # Errors
    ///
    /// Returns the first malformed input as a [`SceneError`].
    pub fn validate(&self, extras: StoneExtras<'_>) -> Result<(), SceneError> {
        super::scene_admission::ValidatedScene::new(self, extras).map(|_| ())
    }

    /// Validates the frame and the source of its SIMD intersection arena.
    ///
    /// # Errors
    ///
    /// Returns [`SceneError::PlaneArena`] for an arena built from different plane data, otherwise
    /// the first error from [`Self::validate`].
    pub fn validate_with_plane_arena(
        &self,
        extras: StoneExtras<'_>,
        arena: &crate::simd::PlanesSoA32,
    ) -> Result<(), SceneError> {
        self.validate(extras)?;
        super::scene_admission::validate_plane_arena(self, arena)
    }
}

/// What rides beside a [`FrameScene`] for the stone itself: its tools, the fluorescence of its
/// material and the surface finish of its facets and edges.
///
/// `FrameScene` carries none of these because it is constructed by struct literal in the desktop,
/// worker and web crates. The CPU tracers (`cpu_frame`) and the path cache
/// take it by value; with no tools, [`Fluorescence::none`] and [`SurfaceScene::IDEAL`] it is
/// [`StoneExtras::plain`], the plain polished stone.
#[derive(Clone, Copy)]
pub struct StoneExtras<'a> {
    /// The tools subtracted from the polyhedron of `FrameScene::planes`.
    pub tools: &'a [ToolPrimitive],
    /// The fluorescence of the material.
    pub fluorescence: &'a Fluorescence,
    /// The per-facet surface words, the faceting machine and the abraded-edge setting.
    pub surface: SurfaceScene<'a>,
}

impl StoneExtras<'static> {
    /// No tools, no fluorescence, an ideal surface.
    #[must_use]
    pub fn plain() -> Self {
        Self {
            tools: &[],
            fluorescence: Fluorescence::none(),
            surface: SurfaceScene::IDEAL,
        }
    }
}

/// The samples of one pass: the absolute index of the first sample and how many follow it.
///
/// The one range every tracer family takes (CPU interleaved and adaptive passes, the Whitted
/// frame and its GPU twin, the GPU accumulate and reference entries), passed by value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SampleRange {
    /// Absolute index of the first sample (a stream position that wraps).
    pub offset: u32,
    /// Number of samples to trace per pixel.
    pub count: u32,
}

impl SampleRange {
    /// `count` samples starting at the absolute sample index `offset`.
    #[must_use]
    pub const fn new(offset: u32, count: u32) -> Self {
        Self { offset, count }
    }
}

/// One interleaved share of a frame's pixels: pixels `first_pixel, first_pixel + stride, ...`.
///
/// Passed by value to the CPU partition tracers of [`super::cpu_frame`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelPartition {
    /// Index of the first pixel of the partition.
    pub first_pixel: u32,
    /// Step between two pixels of the partition (`0` is an empty partition).
    pub stride: u32,
}

/// `width * height`, or `0` when the product does not fit `usize` (a 32-bit target such as
/// `wasm32`, from 65 536 x 65 536 up) or exceeds `limit`; every caller treats `0` as an empty
/// frame, so no buffer is ever shorter than the loops over it assume.
///
/// `limit` is the largest count the target can hold; [`frame_pixel_count`] passes
/// `usize::MAX`, a test passes the 32-bit limit to reach the overflow on a 64-bit host.
pub(crate) fn pixel_count_within(width: u32, height: u32, limit: usize) -> usize {
    usize::try_from(u64::from(width) * u64::from(height))
        .ok()
        .filter(|&count| count <= limit)
        .unwrap_or(0)
}

/// [`pixel_count_within`] for this target's `usize`.
pub(crate) fn frame_pixel_count(width: u32, height: u32) -> usize {
    pixel_count_within(width, height, usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The axis is the direction from the stone to the eye of the scene's own camera, by
    /// the orbit's definition `(cos p sin y, sin p, cos p cos y)` at yaw `y` and pitch `p`. A
    /// lighting that does not stay with the viewer keeps `+Y`. Fails if another camera, the
    /// eye's panned position or the viewing direction itself is taken.
    #[test]
    fn lit_for_viewer_takes_the_scenes_own_camera() {
        use crate::optics::raytracer::LightingPreset;

        let (yaw, pitch) = (0.35_f32, 0.28_f32);
        let camera = Camera::new(yaw, pitch, 5.0, 18.0)
            .expect("a fixed pose is a valid camera")
            .with_pan([0.4, -0.3]);
        let eye = glam::Vec3::new(
            pitch.cos() * yaw.sin(),
            pitch.sin(),
            pitch.cos() * yaw.cos(),
        );
        let material = GemMaterial::diamond();
        for preset in [LightingPreset::IsoHemisphere, LightingPreset::LightTent] {
            let scene = FrameScene {
                camera: &camera,
                width: 4,
                height: 4,
                planes: &[],
                facet_finishes: &[],
                material: &material,
                max_bounces: 1,
                environment: preset.studio(1.0, 0.85, 0.95),
            };
            assert_eq!(scene.environment.sky_axis(), glam::Vec3::Y);
            let axis = scene.lit_for_viewer().environment.sky_axis();
            if preset.stays_with_viewer() {
                assert!((axis - eye).length() < 1e-6, "{axis} against {eye}");
            } else {
                assert_eq!(axis, glam::Vec3::Y, "{preset:?}");
            }
        }
    }

    /// A frame whose pixel count overflows a 32-bit `usize` is empty, never a wrapped
    /// (shorter) count; a count that fits is exact.
    #[test]
    fn an_overflowing_pixel_count_is_empty_instead_of_wrapping() {
        let limit = usize::try_from(u32::MAX).expect("a 32-bit count fits usize");
        assert_eq!(pixel_count_within(65_536, 65_537, limit), 0);
        assert_eq!(pixel_count_within(65_535, 65_537, limit), 65_535 * 65_537);
        assert_eq!(pixel_count_within(65_536, 65_536, limit), 0);
        assert_eq!(pixel_count_within(u32::MAX, u32::MAX, limit), 0);
        assert_eq!(pixel_count_within(65_535, 65_536, limit), 65_535 * 65_536);
        assert_eq!(pixel_count_within(0, u32::MAX, limit), 0);
        assert_eq!(pixel_count_within(1920, 1080, limit), 1920 * 1080);
        assert_eq!(frame_pixel_count(16, 12), 192);
    }
}
