//! Optional work budgets for bounded (mobile) GPU use. Unset limits leave behavior unchanged.
//!
//! Also the one scene-level rule every GPU request obeys whatever the limits: a play-of-color
//! (Bragg) structure whose tentative-collision cap could exceed what the GPU follows is declined
//! ([`bragg_density_decline`]).
use std::cell::Cell;

use glam::DVec3;

use super::{GpuBackend, GpuSceneRef};
use crate::{
    geometry::{GpuFacetPlane, stone_metrics::measure_solid_with_vertices},
    optics::{
        inclusions::bragg::BraggStructure,
        materials::GemMaterial,
        raytracer::scattering::delta_tracking::{
            MAX_TENTATIVE_COLLISIONS, tentative_collision_cap,
        },
    },
    render_setup::hash_planes,
};

/// Decline reason: the Bragg structure needs more tentative collisions per segment than the GPU
/// follows, so the CPU renders the frame with its full cap.
pub const DECLINE_BRAGG_TOO_DENSE: &str = "Play-of-color structure too dense for the GPU";

/// Whether the CPU follows more tentative collisions along a segment of length `longest_segment`
/// through `structure` than the GPU's cap of [`MAX_TENTATIVE_COLLISIONS`].
///
/// The CPU's own cap function decides, so the two cannot drift.
#[must_use]
pub fn bragg_exceeds_gpu_cap(structure: &BraggStructure, longest_segment: f32) -> bool {
    tentative_collision_cap(structure.majorant(), longest_segment) > MAX_TENTATIVE_COLLISIONS
}

thread_local! {
    /// The last stone measured by [`longest_interior_segment`] on this thread, as
    /// `(hash_planes, plane count, longest segment)`. The arrangement enumerates every plane
    /// triple, while a live view asks again on every pass for the same stone; the length is a pure
    /// function of the planes, so reusing it changes no result. The plane count corroborates the
    /// 64-bit hash, so a hash collision between stones of different plane counts cannot reuse a
    /// length.
    static LAST_EXTENT: Cell<Option<(u64, usize, Option<f32>)>> = const { Cell::new(None) };
}

/// The length no interior segment of the stone bounded by `planes` exceeds, in the planes' own
/// (model) units: the diameter of a sphere about the middle of the vertices' bounding box that
/// holds every vertex. `None` when the planes bound no measurable solid.
fn longest_interior_segment(planes: &[GpuFacetPlane]) -> Option<f32> {
    let key = hash_planes(planes);
    let count = planes.len();
    if let Some((_, _, length)) = LAST_EXTENT
        .with(Cell::get)
        .filter(|&(hash, planes_seen, _)| hash == key && planes_seen == count)
    {
        return length;
    }
    let length = measure_longest_interior_segment(planes);
    LAST_EXTENT.with(|last| last.set(Some((key, count, length))));
    length
}

/// [`longest_interior_segment`] without the cache.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a stone's extent in model units is far inside the f32 range"
)]
fn measure_longest_interior_segment(planes: &[GpuFacetPlane]) -> Option<f32> {
    let converted: Vec<(DVec3, f64)> = planes
        .iter()
        .map(|p| {
            (
                DVec3::new(
                    f64::from(p.normal[0]),
                    f64::from(p.normal[1]),
                    f64::from(p.normal[2]),
                ),
                -f64::from(p.d),
            )
        })
        .collect();
    let (_, vertices) = measure_solid_with_vertices(&converted)?;
    let (low, high) = vertices.iter().fold(
        (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
        |(low, high), &v| (low.min(v), high.max(v)),
    );
    let middle = (low + high) * 0.5;
    let radius = vertices
        .iter()
        .map(|&v| (v - middle).length())
        .fold(0.0_f64, f64::max);
    // Rounded up, so the f32 length is never below the f64 one.
    let length = (2.0 * radius) as f32;
    let length = if f64::from(length) < 2.0 * radius {
        length.next_up()
    } else {
        length
    };
    (length.is_finite() && length > 0.0).then_some(length)
}

/// The reason the GPU declines a scene because of its play-of-color structure, `None` when the
/// material has none or the GPU follows every tentative collision the CPU would.
///
/// The CPU follows up to `max(1024, min(2 sigma_bar L + 64, 2^20))` tentative collisions along a
/// segment of length `L`; the GPU never loops past [`MAX_TENTATIVE_COLLISIONS`]. A scene whose
/// longest interior segment `L` (the diameter of the stone's bounding sphere, model units) could
/// need more is left to the CPU, so both follow the same rule. A stone the planes do not bound is
/// not declined here: the GPU's own request checks decide it.
#[must_use]
pub fn bragg_density_decline(
    material: &GemMaterial,
    planes: &[GpuFacetPlane],
) -> Option<&'static str> {
    let structure = *material.oriented_inclusions()?.structure()?;
    let longest = longest_interior_segment(planes)?;
    bragg_exceeds_gpu_cap(&structure, longest).then_some(DECLINE_BRAGG_TOO_DENSE)
}

/// Hard request and dispatch ceilings. These bound work allocation, never final quality.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuWorkLimits {
    pub max_frame_pixels: u64,
    pub max_samples_per_call: u32,
    pub chunk_budget_bytes: usize,
    pub chunks_per_turn: usize,
}

impl GpuWorkLimits {
    /// Budget for the Whitted kernel: at most 16 samples per dispatch.
    pub const WHITTED: Self = Self {
        max_frame_pixels: 1024 * 1024,
        max_samples_per_call: 16,
        chunk_budget_bytes: 4 * 1024 * 1024,
        chunks_per_turn: 1,
    };
    /// Budget for mobile devices: larger frames fall back to the exact CPU tracer.
    pub const MOBILE: Self = Self {
        max_frame_pixels: 512 * 512,
        max_samples_per_call: 1,
        chunk_budget_bytes: 1024 * 1024,
        chunks_per_turn: 1,
    };

    #[must_use]
    pub fn decline_reason(self, scene: &GpuSceneRef<'_>, samples: u32) -> Option<&'static str> {
        let pixels = u64::from(scene.width) * u64::from(scene.height);
        if pixels == 0 {
            Some("Frame has no pixels")
        } else if pixels > self.max_frame_pixels {
            Some("Frame exceeds the configured GPU memory budget")
        } else if samples == 0 {
            Some("No samples requested")
        } else if samples > self.max_samples_per_call {
            Some("Sample batch exceeds the configured GPU dispatch budget")
        } else {
            None
        }
    }
}

#[cfg(feature = "gpu")]
impl GpuBackend {
    /// Acquires an adapter and compiles the megakernel.
    ///
    /// Do this once, off the frame or request path: both steps are slow enough to
    /// matter. A machine with no usable GPU is an expected outcome, logged at `info`,
    /// after which every call declines.
    #[must_use]
    pub fn acquire() -> Self {
        let (backend, decline) = Self::acquire_with_diagnostics();
        if let Some(reason) = decline {
            tracing::info!(%reason, "GPU render backend unavailable, using CPU tracer");
        } else {
            tracing::info!(adapter = ?backend.adapter_label(), "GPU render backend active");
        }
        backend
    }

    /// Probe and shader validation are slow: call off the frame path.
    /// A declined probe keeps the upstream error text for the UI fallback explanation.
    #[must_use]
    pub fn acquire_with_diagnostics() -> (Self, Option<String>) {
        match crate::renderer::gpu::GpuFrameRenderer::new() {
            Ok(renderer) => (Self::from_renderer(renderer), None),
            Err(error) => (Self::disabled(), Some(error.to_string())),
        }
    }

    /// Configures this backend before handing it to execution workers. Batching is
    /// deliberately declined in bounded mode; callers submit single small requests.
    pub fn set_work_limits(&self, limits: GpuWorkLimits) {
        let bounded = GpuWorkLimits {
            max_frame_pixels: limits.max_frame_pixels.max(1),
            max_samples_per_call: limits.max_samples_per_call.max(1),
            chunk_budget_bytes: limits.chunk_budget_bytes.max(12),
            chunks_per_turn: limits.chunks_per_turn.max(1),
        };
        *self
            .limits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(bounded);
    }

    pub(super) fn configured_limits(&self) -> Option<GpuWorkLimits> {
        *self
            .limits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether the configured work limits (none by default) and the scene's play-of-color
    /// structure ([`bragg_density_decline`], which applies with or without limits) admit this
    /// request. A refusal is logged at `debug` with its reason and recorded for
    /// [`Self::last_decline_reason`]; an admitted request clears the record.
    pub(super) fn work_admits(&self, scene: &GpuSceneRef<'_>, samples: u32) -> bool {
        let reason = self
            .configured_limits()
            .and_then(|limits| limits.decline_reason(scene, samples))
            .or_else(|| bragg_density_decline(scene.material, scene.planes));
        let Some(reason) = reason else {
            self.clear_decline();
            return true;
        };
        tracing::debug!("GPU declined: {reason}");
        self.record_decline(reason);
        false
    }
}

#[cfg(not(feature = "gpu"))]
impl GpuBackend {
    #[must_use]
    pub fn acquire_with_diagnostics() -> (Self, Option<String>) {
        (
            Self::disabled(),
            Some("This build does not include device GPU tracing".into()),
        )
    }
    pub const fn set_work_limits(&self, _limits: GpuWorkLimits) {}
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;
    use crate::geometry::cuts::StandardGemCuts;

    fn structure(cell_size: f32, peak_reflectance: f32, lambda_high: f32) -> BraggStructure {
        BraggStructure::new(
            1,
            cell_size,
            (450.0, lambda_high),
            0.05,
            0.8,
            peak_reflectance,
            0.03,
            Vec3::ZERO,
        )
    }

    /// The decline follows the CPU cap's boundary: a segment whose expected collision count keeps
    /// `2 * sigma_bar * L + 64` under 1024 is not declined, one clearly over it is.
    #[test]
    fn the_bragg_decline_sits_at_the_cpu_cap_boundary() {
        let s = structure(0.2, 0.6, 680.0);
        let sigma_bar = s.majorant();
        // `2 * sigma_bar * L + 64 == 1024` at this length; 1 % either side is far beyond f32
        // rounding, so the cap is 1024 below it and over 1024 above it.
        let boundary = 960.0 / (2.0 * sigma_bar);
        assert!(!bragg_exceeds_gpu_cap(&s, boundary * 0.99));
        assert!(bragg_exceeds_gpu_cap(&s, boundary * 1.01));
        // A zero, negative or non-finite length keeps the CPU at its own 1024.
        assert!(!bragg_exceeds_gpu_cap(&s, 0.0));
        assert!(!bragg_exceeds_gpu_cap(&s, -1.0));
        assert!(!bragg_exceeds_gpu_cap(&s, f32::NAN));
    }

    /// A stone with a dense structure is declined with the fixed reason; the same stone with the
    /// default opal structure, or with none, is not.
    #[test]
    fn a_dense_structure_declines_and_the_default_opal_does_not() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let plain = GemMaterial::diamond();
        assert_eq!(bragg_density_decline(&plain, &planes), None);

        let opal = plain.with_structure(structure(0.2, 0.6, 680.0));
        assert_eq!(bragg_density_decline(&opal, &planes), None);

        // cell 0.01, R0 0.95, reaching the second order: sigma_bar is about 300 per model unit,
        // so any interior segment longer than 1.6 model units (the standard brilliant's girdle
        // radius is 1.0) passes the cap of 1024.
        let dense = GemMaterial::diamond().with_structure(structure(0.01, 0.95, 900.0));
        assert_eq!(
            bragg_density_decline(&dense, &planes),
            Some(DECLINE_BRAGG_TOO_DENSE)
        );
        assert_eq!(
            DECLINE_BRAGG_TOO_DENSE,
            "Play-of-color structure too dense for the GPU"
        );
    }

    /// A set of planes that bounds no solid never declines on its own: the GPU's request checks
    /// decide it.
    #[test]
    fn an_unbounded_stone_is_not_declined_for_its_structure() {
        let dense = GemMaterial::diamond().with_structure(structure(0.01, 0.95, 900.0));
        assert_eq!(bragg_density_decline(&dense, &[]), None);
    }
}
