//! Optional work budgets for bounded (mobile) GPU use. Unset limits leave behavior unchanged.
//!
//! Also the one scene-level rule every GPU request obeys whatever the limits: a play-of-color
//! (Bragg) structure whose tentative-collision cap could exceed what the GPU follows is declined
//! ([`bragg_density_decline`]).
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

/// The length no interior segment of a stone exceeds, in the planes' own (model) units: the
/// diameter of a sphere about the middle of the vertices' bounding box that holds every vertex.
///
/// The measurement enumerates every plane triple, so the owner of a scene that renders the same
/// stone pass after pass measures once and carries the value in
/// [`GpuSceneRef::interior_extent`](super::GpuSceneRef::interior_extent).
#[derive(Debug, Clone, PartialEq)]
pub struct InteriorExtent {
    plane_bits: std::sync::Arc<[[u32; 4]]>,
    length: Option<f32>,
}

impl InteriorExtent {
    /// Measures the stone bounded by `planes`. The length is `None` when the planes bound no
    /// measurable solid.
    #[must_use]
    pub fn measure(planes: &[GpuFacetPlane]) -> Self {
        #[cfg(test)]
        measure_count::bump();
        Self {
            plane_bits: planes.iter().map(plane_bits).collect(),
            length: measure_longest_interior_segment(planes),
        }
    }

    /// The longest interior segment, `None` when the planes bound no measurable solid.
    #[must_use]
    pub const fn length(&self) -> Option<f32> {
        self.length
    }

    /// Whether this extent was measured from these exact plane inputs.
    #[must_use]
    pub fn matches(&self, planes: &[GpuFacetPlane]) -> bool {
        self.plane_bits.len() == planes.len()
            && self
                .plane_bits
                .iter()
                .copied()
                .eq(planes.iter().map(plane_bits))
    }

    pub(crate) fn for_planes(planes: &[GpuFacetPlane], carried: Option<&Self>) -> Self {
        carried
            .filter(|extent| extent.matches(planes))
            .cloned()
            .unwrap_or_else(|| Self::measure(planes))
    }
}

fn plane_bits(plane: &GpuFacetPlane) -> [u32; 4] {
    [plane.normal[0], plane.normal[1], plane.normal[2], plane.d].map(f32::to_bits)
}

/// Counts the measurements of the current test thread.
#[cfg(test)]
mod measure_count {
    use std::cell::Cell;

    std::thread_local! {
        static MEASURED: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn bump() {
        MEASURED.with(|count| count.set(count.get() + 1));
    }

    pub(super) fn get() -> usize {
        MEASURED.with(Cell::get)
    }
}

/// The length of the longest interior segment of the stone bounded by `planes`.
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
    // A stone's extent in model units is far inside the f32 range.
    let length = crate::cast::f64_to_f32(2.0 * radius);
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
///
/// `extent` is the scene's [`InteriorExtent`] of `planes` when its owner measured it; `None`
/// measures for this call. A material without a structure measures nothing.
#[must_use]
pub fn bragg_density_decline(
    material: &GemMaterial,
    planes: &[GpuFacetPlane],
    extent: Option<&InteriorExtent>,
) -> Option<&'static str> {
    let structure = *material.oriented_inclusions()?.structure()?;
    let extent = InteriorExtent::for_planes(planes, extent);
    let longest = extent.length()?;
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

#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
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

    /// Why a pass exceeds either its configured work budget or the dispatch limit.
    pub(super) fn work_decline(
        &self,
        scene: &GpuSceneRef<'_>,
        samples: u32,
    ) -> Option<&'static str> {
        let reason = self
            .configured_limits()
            .and_then(|limits| limits.decline_reason(scene, samples))
            .or_else(|| {
                crate::renderer::gpu::frame::check_sample_count(samples)
                    .err()
                    .map(|error| crate::renderer::gpu::frame::error_reason(&error))
            })?;
        tracing::debug!("GPU declined: {reason}");
        Some(reason)
    }
}

#[cfg(any(not(feature = "gpu"), target_arch = "wasm32"))]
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

#[cfg(all(test, feature = "gpu", not(target_arch = "wasm32")))]
mod bragg_route_tests;

#[cfg(test)]
fn structure(cell_size: f32, peak_reflectance: f32, lambda_high: f32) -> BraggStructure {
    BraggStructure::new(crate::optics::inclusions::bragg::BraggParams {
        seed: 1,
        cell_size,
        lambda_range_nm: (450.0, lambda_high),
        purity: 0.05,
        coverage: 0.8,
        peak_reflectance,
        mosaic: 0.03,
        normal: glam::Vec3::ZERO,
    })
}

/// Find adjacent representable cell sizes on the CPU's collision-cap transition.
#[cfg(all(test, feature = "gpu", not(target_arch = "wasm32")))]
fn adjacent_bragg_structures(length: f32) -> (BraggStructure, BraggStructure) {
    let cap = |bits| {
        let fixture = structure(f32::from_bits(bits), 0.95, 900.0);
        tentative_collision_cap(fixture.majorant(), length)
    };
    let mut dense = 0.002_f32.to_bits();
    let mut sparse = 0.2_f32.to_bits();
    assert!(cap(dense) > 1024);
    assert_eq!(cap(sparse), 1024);
    while sparse - dense > 1 {
        let mid = dense + (sparse - dense) / 2;
        if cap(mid) > 1024 {
            dense = mid;
        } else {
            sparse = mid;
        }
    }
    let admissible = structure(f32::from_bits(sparse), 0.95, 900.0);
    let refused = structure(f32::from_bits(dense), 0.95, 900.0);
    assert_eq!(cap(sparse), 1024);
    assert_eq!(cap(dense), 1025);
    assert_eq!(dense + 1, sparse);
    (admissible, refused)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::cuts::StandardGemCuts;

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

    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    #[test]
    fn bragg_gpu_entries_agree_at_adjacent_collision_caps() {
        use crate::{
            optics::raytracer::{Camera, Estimator, LightingPreset, surface::SurfaceScene},
            renderer::{
                adaptive::LiveTiles,
                frame_scene::FrameScene,
                gpu::{
                    event_wavefront::{EventWavefrontRenderer, EwError, LivePassRequest},
                    frame::{GpuFrameError, GpuFrameRenderer, SortedSwitch},
                    test_support::context_or_skip,
                },
                gpu_backend::{GpuSceneDecline, admission},
            },
        };
        use glam::Vec3;

        let name = "bragg_gpu_entries_agree_at_adjacent_collision_caps";
        let Some(ctx) = context_or_skip(name) else {
            return;
        };
        let mut mega = GpuFrameRenderer::with_context(ctx.clone()).expect("regular renderer");
        let mut event = EventWavefrontRenderer::new(ctx);
        mega.set_estimator(Some(Estimator::Branching));
        mega.set_sorted(SortedSwitch::Off);
        mega.set_stage_ends(Some(Vec::new()));
        event.set_estimator(Some(Estimator::Branching));
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("camera");
        let planes = StandardGemCuts::standard_round_brilliant();
        let extent = InteriorExtent::measure(&planes);
        let (good, dense) = adjacent_bragg_structures(extent.length().expect("bounded solid"));
        let live = LiveTiles::all(8, 8, 8);
        let light = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
        let sentinel = Vec3::splat(1.0);

        for (structure, expected) in [(good, None), (dense, Some(GpuSceneDecline::BraggDensity))] {
            let material = GemMaterial::diamond().with_structure(structure);
            let scene = FrameScene {
                camera: &camera,
                width: 8,
                height: 8,
                planes: &planes,
                facet_finishes: &[],
                material: &material,
                max_bounces: 6,
                environment: light,
            };
            for carried in [None, Some(&extent)] {
                assert_eq!(
                    admission::admit(&scene, &[], SurfaceScene::IDEAL, carried).err(),
                    expected
                );
            }
            let mut reference = [sentinel; 64];
            let mut sum = [sentinel; 64];
            let mut live_sum = [sentinel; 64];
            let mut live_odd = [sentinel; 64];
            let a = mega.accumulate(&scene, 1, 2, &mut reference);
            let b = pollster::block_on(event.accumulate(&scene, 1, 2, &mut sum));
            let request = LivePassRequest {
                scene: &scene,
                tools: &[],
                live: &live,
                sample_offset: 1,
                spp: 2,
            };
            let c = pollster::block_on(event.accumulate_live_with_tools(
                request,
                &mut live_sum,
                &mut live_odd,
            ));

            if let Some(reason) = expected {
                assert!(matches!(a, Err(GpuFrameError::SceneDeclined(got)) if got == reason));
                assert!(matches!(b, Err(EwError::SceneDeclined(got)) if got == reason));
                assert!(matches!(c, Err(EwError::SceneDeclined(got)) if got == reason));
                assert_eq!(
                    (reference, sum, live_sum, live_odd),
                    (
                        [sentinel; 64],
                        [sentinel; 64],
                        [sentinel; 64],
                        [sentinel; 64]
                    )
                );
            } else {
                a.expect("regular renderer admits the largest safe density");
                b.expect("event renderer admits the largest safe density");
                c.expect("live event renderer admits the largest safe density");
                assert_twin_frames(&reference, &sum, &live_sum, sentinel);
            }
        }

        let bounded = GemMaterial::diamond().with_structure(good);
        assert_bragg_declines_oversized_solids(&bounded, &camera, &extent, light);
    }

    /// The regular frame `reference`, the event frame `sum` and the live event frame `live_sum`
    /// (all offset by `sentinel`) agree within the twin and tolerance gates.
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    fn assert_twin_frames(
        reference: &[glam::Vec3; 64],
        sum: &[glam::Vec3; 64],
        live_sum: &[glam::Vec3; 64],
        sentinel: glam::Vec3,
    ) {
        use crate::renderer::gpu::event_wavefront::compare::compare_frames;

        let reference = reference.map(|pixel| pixel - sentinel);
        let sum = sum.map(|pixel| pixel - sentinel);
        assert!(reference.iter().any(|pixel| pixel.y > 0.0));
        assert!(reference.iter().chain(&sum).all(|pixel| pixel.is_finite()));
        let difference = compare_frames(&reference, &sum, 2);
        assert!(difference.twin_passed(64), "{difference:?}");
        let live_xyz = live_sum.map(|pixel| pixel - sentinel);
        let live_difference = compare_frames(&sum, &live_xyz, 2);
        assert!(live_difference.tol_passed(64), "{live_difference:?}");
    }

    /// A bounded Bragg `material` is declined, with and without a carried `extent`, on an
    /// enlarged solid (density) and on an unbounded one (extent).
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    fn assert_bragg_declines_oversized_solids(
        bounded: &GemMaterial,
        camera: &crate::optics::raytracer::Camera,
        extent: &InteriorExtent,
        light: crate::optics::raytracer::EnvironmentSource<'_>,
    ) {
        use crate::{
            optics::raytracer::surface::SurfaceScene,
            renderer::{
                frame_scene::FrameScene,
                gpu_backend::{GpuSceneDecline, admission},
            },
        };

        let enlarged = scaled_brilliant(2.0);
        let unbounded = [GpuFacetPlane {
            normal: [1.0, 0.0, 0.0],
            d: 0.0,
        }];
        for (planes, reason) in [
            (&enlarged[..], GpuSceneDecline::BraggDensity),
            (&unbounded[..], GpuSceneDecline::BraggExtent),
        ] {
            let scene = FrameScene {
                camera,
                width: 8,
                height: 8,
                planes,
                facet_finishes: &[],
                material: bounded,
                max_bounces: 6,
                environment: light,
            };
            for carried in [None, Some(extent)] {
                assert_eq!(
                    admission::admit(&scene, &[], SurfaceScene::IDEAL, carried).err(),
                    Some(reason)
                );
            }
        }
    }

    /// A stone with a dense structure is declined with the fixed reason; the same stone with the
    /// default opal structure, or with none, is not.
    #[test]
    fn a_dense_structure_declines_and_the_default_opal_does_not() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let plain = GemMaterial::diamond();
        assert_eq!(bragg_density_decline(&plain, &planes, None), None);

        let opal = plain.with_structure(structure(0.2, 0.6, 680.0));
        assert_eq!(bragg_density_decline(&opal, &planes, None), None);

        // cell 0.01, R0 0.95, reaching the second order: sigma_bar is about 300 per model unit,
        // so any interior segment longer than 1.6 model units (the standard brilliant's girdle
        // radius is 1.0) passes the cap of 1024.
        let dense = GemMaterial::diamond().with_structure(structure(0.01, 0.95, 900.0));
        assert_eq!(
            bragg_density_decline(&dense, &planes, None),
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
        assert_eq!(bragg_density_decline(&dense, &[], None), None);
    }

    /// The standard brilliant with every plane offset scaled by `factor`.
    fn scaled_brilliant(factor: f32) -> Vec<GpuFacetPlane> {
        StandardGemCuts::standard_round_brilliant()
            .into_iter()
            .map(|plane| GpuFacetPlane {
                normal: plane.normal,
                d: plane.d * factor,
            })
            .collect()
    }

    fn dense_material() -> GemMaterial {
        GemMaterial::diamond().with_structure(structure(0.01, 0.95, 900.0))
    }

    /// The two stones of the extent tests: `small` stays under the cap of the dense structure,
    /// `large` exceeds it.
    fn small_and_large() -> (Vec<GpuFacetPlane>, Vec<GpuFacetPlane>) {
        let (small, large) = (scaled_brilliant(0.5), scaled_brilliant(1.0));
        let dense = dense_material();
        let structure = *dense
            .oriented_inclusions()
            .and_then(|inclusions| inclusions.structure())
            .expect("the dense material has a structure");
        let measured = |planes: &[GpuFacetPlane]| {
            InteriorExtent::measure(planes)
                .length()
                .expect("the brilliant bounds a solid")
        };
        assert!(!bragg_exceeds_gpu_cap(&structure, measured(&small)));
        assert!(bragg_exceeds_gpu_cap(&structure, measured(&large)));
        (small, large)
    }

    /// No memo of the interior extent. The decline of a stone does not
    /// depend on which stone the thread asked about before.
    #[test]
    fn the_play_of_color_decline_keeps_no_memory_between_calls() {
        let (small, large) = small_and_large();
        let dense = dense_material();
        let declined = Some(DECLINE_BRAGG_TOO_DENSE);
        assert_eq!(bragg_density_decline(&dense, &large, None), declined);
        assert_eq!(bragg_density_decline(&dense, &small, None), None);
        assert_eq!(bragg_density_decline(&dense, &large, None), declined);
    }

    /// No memo of the interior extent. A measured extent that fits the
    /// planes decides the same as no extent.
    #[test]
    fn the_play_of_color_decline_uses_the_extent_of_the_scene() {
        let (small, large) = small_and_large();
        let dense = dense_material();
        let carried = Some(InteriorExtent::measure(&large));
        assert_eq!(
            bragg_density_decline(&dense, &large, carried.as_ref()),
            Some(DECLINE_BRAGG_TOO_DENSE)
        );
        let carried = Some(InteriorExtent::measure(&small));
        assert_eq!(
            bragg_density_decline(&dense, &small, carried.as_ref()),
            None
        );
        let before = measure_count::get();
        assert_eq!(
            bragg_density_decline(&dense, &small, carried.as_ref()),
            None
        );
        assert_eq!(measure_count::get(), before);
        assert_eq!(
            bragg_density_decline(&dense, &large, carried.as_ref()),
            Some(DECLINE_BRAGG_TOO_DENSE)
        );
        assert_eq!(measure_count::get(), before + 1);
    }

    /// The admission of a scene with a structure measures the
    /// stone once per geometry. Carrying the extent it handed out (as the turns of one request do)
    /// costs no further measurement, however often the scene is admitted again.
    #[cfg(feature = "gpu")]
    #[test]
    fn a_carried_extent_is_measured_once_per_geometry_over_repeated_admissions() {
        use crate::{
            optics::raytracer::{Camera, LightingPreset, surface::SurfaceScene},
            renderer::{frame_scene::FrameScene, gpu_backend::admission},
        };

        let (small, _) = small_and_large();
        let dense = dense_material();
        let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("camera");
        let scene = FrameScene {
            camera: &camera,
            width: 8,
            height: 8,
            planes: &small,
            facet_finishes: &[],
            material: &dense,
            max_bounces: 6,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        };
        let before = measure_count::get();
        let first = admission::admit(&scene, &[], SurfaceScene::IDEAL, None)
            .unwrap_or_else(|_| panic!("the small stone is admitted"));
        assert_eq!(
            measure_count::get() - before,
            1,
            "the first admission measures once"
        );
        let carried = first.extent;
        assert!(carried.is_some(), "a structure hands its extent out");
        for _ in 0..3 {
            let again = admission::admit(&scene, &[], SurfaceScene::IDEAL, carried.as_ref())
                .unwrap_or_else(|_| panic!("the small stone is admitted again"));
            assert_eq!(again.extent, carried);
        }
        assert_eq!(
            measure_count::get() - before,
            1,
            "admitting the same geometry again measured it again"
        );
    }

    /// No memo of the interior extent. A material without a structure
    /// measures nothing, and each call without a carried extent measures once.
    #[test]
    fn the_extent_is_measured_per_call_and_only_for_a_structure() {
        let (_, large) = small_and_large();
        let plain = GemMaterial::diamond();
        let before = measure_count::get();
        assert_eq!(bragg_density_decline(&plain, &large, None), None);
        assert_eq!(measure_count::get(), before);
        let carried = Some(InteriorExtent::measure(&large));
        let before = measure_count::get();
        assert_eq!(
            bragg_density_decline(&plain, &large, carried.as_ref()),
            None
        );
        assert_eq!(measure_count::get(), before);

        let dense = dense_material();
        let before = measure_count::get();
        let _ = bragg_density_decline(&dense, &large, None);
        let _ = bragg_density_decline(&dense, &large, None);
        assert_eq!(measure_count::get() - before, 2);
    }
}
