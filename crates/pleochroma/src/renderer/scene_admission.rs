//! Invariants shared by the CPU and GPU frame entries.

#[cfg(test)]
mod tests;

use std::fmt;

use glam::Vec3;

use crate::optics::{
    materials::MaterialProblem,
    raytracer::{MAX_TRACER_BOUNCES, camera::is_projection_scale, surface::PreparedSurface},
};

use super::frame_scene::{FrameScene, StoneExtras};

/// A malformed frame description.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneError {
    /// The frame's linear pixel indices or host buffer cannot be represented.
    FrameSize,
    /// A frame dimension exceeds the exact integer range of binary32 raster coordinates.
    RasterPrecision,
    /// The camera contains unusable values.
    Camera,
    /// A plane has a non-finite value or a degenerate normal.
    Plane(usize),
    /// A caller-provided intersection arena belongs to different plane data.
    PlaneArena,
    /// A concave tool has an invalid shape, pose or sweep.
    Tool(usize),
    /// The material violates its shared physics invariants.
    Material(MaterialProblem),
    /// A position-dependent absorption profile is invalid.
    Zoning,
    /// A physical surface setting or scratch basis is invalid.
    Surface,
    /// The lighting source has a non-finite coefficient or a sky axis that is not a unit
    /// vector.
    Environment,
    /// An interleaved pixel partition has stride 0, so it owns no pixels.
    Partition,
    /// A caller-provided accumulation buffer or live-tile set does not describe this frame: its
    /// length is not one entry per pixel, or it was built for another frame size.
    Buffer,
    /// A traced pass lost light to failed crystal boundary field solves, so it is not a
    /// measurement of the affected pixels.
    FieldSolve {
        /// The number of affected pixels.
        pixels: usize,
        /// The number of failed channel solves.
        solves: u64,
    },
}

impl SceneError {
    /// A stable reason for callers with a static-string status interface.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::FrameSize => "The frame dimensions exceed the pixel index or host buffer limit",
            Self::RasterPrecision => "The frame dimension exceeds the raster coordinate precision",
            Self::Camera => "The camera has invalid origin, axes or field of view",
            Self::Plane(_) => "The scene has an invalid facet plane",
            Self::PlaneArena => "The intersection arena does not match the scene planes",
            Self::Tool(_) => "The scene has an invalid concave tool",
            Self::Material(_) => "The scene has an invalid material",
            Self::Zoning => "The scene has invalid color zoning",
            Self::Surface => "The scene has invalid surface settings",
            Self::Environment => "The scene has invalid lighting coefficients",
            Self::Partition => "The pixel partition has stride 0",
            Self::Buffer => {
                "The accumulation buffer does not have one entry per pixel of the frame"
            }
            Self::FieldSolve { .. } => {
                "A crystal boundary solve failed, so some light of the frame is missing"
            }
        }
    }
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())?;
        match self {
            Self::Plane(index) | Self::Tool(index) => write!(f, " at index {index}"),
            Self::Material(problem) => write!(f, " ({problem})"),
            Self::FieldSolve { pixels, solves } => {
                write!(f, " ({solves} solves in {pixels} pixels)")
            }
            _ => Ok(()),
        }
    }
}

impl std::error::Error for SceneError {}

#[cfg(feature = "gpu")]
pub const SCRATCH_ALLOCATION_FAILED: &str = "Unable to reserve the frame accumulation buffer";

#[cfg(feature = "gpu")]
pub fn resize_sums(buffer: &mut Vec<Vec3>, pixels: usize) -> Result<(), &'static str> {
    buffer.clear();
    buffer
        .try_reserve_exact(pixels)
        .map_err(|_| SCRATCH_ALLOCATION_FAILED)?;
    buffer.resize(pixels, Vec3::ZERO);
    Ok(())
}

use crate::optics::raytracer::{EnvironmentSource, surface::SurfaceScene};

fn validate_environment(environment: EnvironmentSource<'_>) -> Result<(), SceneError> {
    let finite = match environment {
        EnvironmentSource::Studio {
            exposure,
            light_yaw,
            light_pitch,
            backdrop,
            surface_glare,
            head_shadow_deg,
            sky_axis,
            ..
        } => {
            unit_axis(sky_axis)
                && [
                    exposure,
                    light_yaw,
                    light_pitch,
                    backdrop,
                    surface_glare,
                    head_shadow_deg,
                ]
                .into_iter()
                .all(f32::is_finite)
        }
        EnvironmentSource::HdrMap { exposure, .. } => exposure.is_finite(),
    };
    if finite {
        Ok(())
    } else {
        Err(SceneError::Environment)
    }
}

pub fn validate_surface(surface: SurfaceScene<'_>) -> Result<(), SceneError> {
    let edge = surface.edge;
    let machine = surface.machine;
    if [edge.width, edge.alpha, edge.halo_rq_nm]
        .into_iter()
        .any(|v| !v.is_finite() || v < 0.0)
        || [
            machine.arm_offset_deg,
            machine.lap_radius_mm,
            machine.mast_distance_mm,
            machine.sweep.inner_mm,
            machine.sweep.outer_mm,
        ]
        .into_iter()
        .any(|v| !v.is_finite())
        || !unit_axis(surface.scratch.up)
        || !unit_axis(surface.scratch.side)
        || surface.scratch.up.dot(surface.scratch.side).abs() > UNIT_TOLERANCE
    {
        return Err(SceneError::Surface);
    }
    Ok(())
}

/// Index and allocation bounds for one full frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameLayout {
    pixels: usize,
}

impl FrameLayout {
    pub(crate) fn new(width: u32, height: u32) -> Result<Self, SceneError> {
        Self::for_host_limit(width, height, isize::MAX as u64)
    }

    fn for_host_limit(width: u32, height: u32, host_limit: u64) -> Result<Self, SceneError> {
        let pixel_count = u64::from(width) * u64::from(height);
        let pixels = u32::try_from(pixel_count).map_err(|_| SceneError::FrameSize)?;
        // Both tracers project u32 pixel coordinates through binary32 camera uniforms.
        if pixels > 0 && width.max(height) > 1 << f32::MANTISSA_DIGITS {
            return Err(SceneError::RasterPrecision);
        }
        if pixel_count * size_of::<Vec3>() as u64 > host_limit {
            return Err(SceneError::FrameSize);
        }
        let pixels = usize::try_from(pixels).map_err(|_| SceneError::FrameSize)?;
        Ok(Self { pixels })
    }

    pub(crate) const fn tile_count(width: u32, height: u32, tile: u32) -> Option<u32> {
        width.div_ceil(tile).checked_mul(height.div_ceil(tile))
    }

    pub(crate) const fn pixels(self) -> usize {
        self.pixels
    }
}

/// A checked borrow of the frame and extras. The inputs cannot change while the result is in use.
pub struct ValidatedScene<'s, 'a, 'e> {
    scene: &'s FrameScene<'a>,
    extras: StoneExtras<'e>,
    layout: FrameLayout,
}

impl<'s, 'a, 'e> ValidatedScene<'s, 'a, 'e> {
    pub(crate) fn new(
        scene: &'s FrameScene<'a>,
        extras: StoneExtras<'e>,
    ) -> Result<Self, SceneError> {
        let layout = FrameLayout::new(scene.width, scene.height)?;
        let camera = scene.camera;
        if !camera.origin.is_finite()
            || !is_projection_scale(camera.fov_tan)
            || !camera_frame_is_orthonormal(camera.forward, camera.right, camera.up)
        {
            return Err(SceneError::Camera);
        }
        validate_environment(scene.environment)?;
        validate_surface(extras.surface)?;
        scene.material.validate().map_err(SceneError::Material)?;
        if let Some(zones) = scene.material.zoning.as_ref()
            && (crate::optics::raytracer::zoned::zoned_path_scale(scene.material).is_none()
                || zones.validate().is_err())
        {
            return Err(SceneError::Zoning);
        }
        for (index, plane) in scene.planes.iter().enumerate() {
            if !unit_axis(Vec3::from_array(plane.normal)) || !plane.d.is_finite() {
                return Err(SceneError::Plane(index));
            }
        }
        for (index, tool) in extras.tools.iter().enumerate() {
            tool.validate().map_err(|_| SceneError::Tool(index))?;
        }
        Ok(Self {
            scene,
            extras,
            layout,
        })
    }

    pub(crate) const fn layout(&self) -> FrameLayout {
        self.layout
    }

    pub(crate) const fn bounce_budget(&self) -> u32 {
        effective_bounces(self.scene.max_bounces)
    }

    pub(crate) fn prepare_surface(&self) -> PreparedSurface<'a, 'e> {
        PreparedSurface::new(
            self.scene.facet_finishes,
            self.extras.surface,
            self.scene
                .planes
                .len()
                .saturating_add(self.extras.tools.len()),
        )
    }
}

pub fn validate_plane_arena(
    scene: &FrameScene<'_>,
    arena: &crate::simd::PlanesSoA32,
) -> Result<(), SceneError> {
    if !arena.matches_planes(scene.planes) {
        return Err(SceneError::PlaneArena);
    }
    Ok(())
}

pub const fn effective_bounces(requested: u32) -> u32 {
    if requested < MAX_TRACER_BOUNCES {
        requested
    } else {
        MAX_TRACER_BOUNCES
    }
}

// Match the B-rep's 1e-4 unit-normal tolerance. The squared-length interval avoids a
// square root and leaves room for the rounding of imported f32 planes and rolled cameras.
const UNIT_TOLERANCE: f32 = 1e-4;

/// Whether `axis` is finite and of length 1 within `1e-4`.
pub fn unit_axis(axis: Vec3) -> bool {
    let low = 1.0 - UNIT_TOLERANCE;
    let high = 1.0 + UNIT_TOLERANCE;
    (low * low..=high * high).contains(&axis.length_squared())
}

fn camera_frame_is_orthonormal(forward: Vec3, right: Vec3, up: Vec3) -> bool {
    [forward, right, up].into_iter().all(unit_axis)
        && forward.dot(right).abs() <= UNIT_TOLERANCE
        && forward.dot(up).abs() <= UNIT_TOLERANCE
        && right.dot(up).abs() <= UNIT_TOLERANCE
}
