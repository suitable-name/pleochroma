//! Native GPU tests of the size checks that precede every allocation and every GPU call of an
//! event wavefront pass, at both entry points (the ordinary and the live pass).
//!
//! Skips cleanly if no GPU adapter is available, unless `PLEOCHROMA_REQUIRE_GPU=1` is set.

use glam::Vec3;

use super::{
    EventWavefrontRenderer, EwError, LivePassRequest, accumulate::check_samples_per_pixel,
};
use crate::{
    geometry::{GpuFacetPlane, cuts::StandardGemCuts},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
    renderer::{adaptive::LiveTiles, frame_scene::FrameScene, gpu::test_support::context_or_skip},
};

/// The parts of a Spinel scene a [`FrameScene`] borrows.
struct Stone {
    camera: Camera,
    planes: Vec<GpuFacetPlane>,
    material: GemMaterial,
}

impl Stone {
    fn new() -> Self {
        Self {
            camera: Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera"),
            planes: StandardGemCuts::standard_round_brilliant(),
            material: GemMaterial::by_name("Spinel").expect("Spinel is a built-in material"),
        }
    }

    /// A square frame of `side` pixels.
    fn scene(&self, side: u32) -> FrameScene<'_> {
        FrameScene {
            camera: &self.camera,
            width: side,
            height: side,
            planes: &self.planes,
            facet_finishes: &[],
            material: &self.material,
            max_bounces: 6,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        }
    }
}

/// One live pass over every tile of `scene` into `sum` and `half_b`.
fn live_pass(
    renderer: &mut EventWavefrontRenderer,
    scene: &FrameScene<'_>,
    spp: u32,
    (sum, half_b): (&mut [Vec3], &mut [Vec3]),
) -> Result<(), EwError> {
    let live = LiveTiles::all(scene.width, scene.height, 16);
    pollster::block_on(renderer.accumulate_live_with_tools(
        LivePassRequest {
            scene,
            tools: &[],
            live: &live,
            sample_offset: 0,
            spp,
        },
        sum,
        half_b,
    ))
}

/// What a refused request must leave alone: the bind-group builds, the compiled pipelines, the
/// timing estimate.
fn untouched_state(renderer: &EventWavefrontRenderer) -> (u32, Vec<String>, Option<f64>) {
    let mut compiled: Vec<String> = renderer
        .compiled_pipelines()
        .map(|pipeline| format!("{pipeline:?}"))
        .collect();
    compiled.sort();
    (
        renderer.bind_builds(),
        compiled,
        renderer.ns_per_tuple_ema(),
    )
}

/// A sample count above what one chunk holds is refused at the ordinary entry and at the
/// live entry, before any GPU work: the caller's buffers, the bind-group builds, the compiled
/// pipelines and the timing estimate stay as they were, the device records no failure, and a
/// normal render follows. Deleting the `check_samples_per_pixel` call of either entry fails it.
#[test]
fn ew_more_samples_than_one_chunk_holds_are_refused_at_both_entries() {
    let name = "ew_more_samples_than_one_chunk_holds_are_refused_at_both_entries";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let mut renderer = EventWavefrontRenderer::new(ctx);
    let max = renderer.max_samples_per_pixel();
    assert!(max >= 1 && max < u32::MAX as usize, "{max}");
    let too_many = u32::try_from(max + 1).expect("one more than the bound fits a u32");
    let binding = renderer
        .context()
        .device
        .limits()
        .max_storage_buffer_binding_size;
    assert!(check_samples_per_pixel(u32::try_from(max).expect("fits"), binding).is_ok());

    let stone = Stone::new();
    let scene = stone.scene(16);
    let pixels = 16 * 16;
    let mut warm = vec![Vec3::ZERO; pixels];
    pollster::block_on(renderer.accumulate(&scene, 0, 1, &mut warm)).expect("a warm-up pass");
    let before = untouched_state(&renderer);

    let pattern = Vec3::new(1.0, 2.0, 3.0);
    let mut accum = vec![pattern; pixels];
    let error = pollster::block_on(renderer.accumulate(&scene, 0, too_many, &mut accum))
        .expect_err("more samples than one chunk holds");
    assert!(
        matches!(error, EwError::InvalidBufferSize { expected, actual }
            if expected == max && actual == max + 1),
        "{error:?}"
    );
    assert_eq!(accum, vec![pattern; pixels], "the refused pass wrote");

    let (mut sum, mut half_b) = (vec![pattern; pixels], vec![pattern; pixels]);
    let error = live_pass(&mut renderer, &scene, too_many, (&mut sum, &mut half_b))
        .expect_err("more samples than one chunk holds, live");
    assert!(
        matches!(error, EwError::InvalidBufferSize { expected, actual }
            if expected == max && actual == max + 1),
        "{error:?}"
    );
    assert!(
        sum.iter().chain(&half_b).all(|p| *p == pattern),
        "the refused live pass wrote"
    );

    assert_eq!(untouched_state(&renderer), before);
    assert_eq!(renderer.context().failure(), None);
    assert!(renderer.check_uncaptured_error().is_ok());
    let mut after = vec![Vec3::ZERO; pixels];
    pollster::block_on(renderer.accumulate(&scene, 0, 1, &mut after))
        .expect("a normal pass renders after the refusals");
}

#[test]
fn ew_one_pixel_fits_exactly_at_the_real_device_binding_limit() {
    use crate::renderer::gpu::test_support::low_limit_context;

    const SPP: u32 = 1024;
    const BINDING: u64 = 288 * SPP as u64;
    let name = "ew_one_pixel_fits_exactly_at_the_real_device_binding_limit";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let low = low_limit_context(&ctx, BINDING);
    let mut renderer = EventWavefrontRenderer::new(low);
    assert_eq!(renderer.max_samples_per_pixel(), SPP as usize);
    let stone = Stone::new();
    let scene = stone.scene(1);

    for spp in [SPP - 1, SPP] {
        let mut ordinary = [Vec3::ZERO; 1];
        let (mut sum, mut odd) = ([Vec3::ZERO; 1], [Vec3::ZERO; 1]);
        pollster::block_on(renderer.accumulate(&scene, 0, spp, &mut ordinary))
            .expect("one complete pixel fits");
        live_pass(&mut renderer, &scene, spp, (&mut sum, &mut odd))
            .expect("the next live pass uses the same legal tuples");
        let difference = super::compare::compare_frames(&ordinary, &sum, spp);
        assert!(difference.tol_passed(1), "{difference:?}");
        assert!(ordinary[0].is_finite() && ordinary[0].y > 0.0);
    }

    let before = untouched_state(&renderer);
    let (mut sum, mut odd) = ([Vec3::ONE; 1], [Vec3::ONE; 1]);
    let error = live_pass(&mut renderer, &scene, SPP + 1, (&mut sum, &mut odd))
        .expect_err("one sample beyond the complete binding");
    assert!(matches!(
        error,
        EwError::InvalidBufferSize {
            expected: 1024,
            actual: 1025
        }
    ));
    assert_eq!((sum, odd), ([Vec3::ONE; 1], [Vec3::ONE; 1]));
    assert_eq!(untouched_state(&renderer), before);
    assert_eq!(renderer.context().failure(), None);
}

/// A 65536 x 65536 frame exceeds the GPU's u32 pixel indices. Both the ordinary
/// and live entries report a frame-size error before they allocate GPU memory.
#[test]
fn ew_a_frame_of_two_to_the_32_pixels_is_refused_by_size() {
    let name = "ew_a_frame_of_two_to_the_32_pixels_is_refused_by_size";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let mut renderer = EventWavefrontRenderer::new(ctx);
    let stone = Stone::new();
    let scene = stone.scene(65_536);

    let mut accum: Vec<Vec3> = Vec::new();
    let error = pollster::block_on(renderer.accumulate(&scene, 0, 1, &mut accum))
        .expect_err("an empty buffer cannot hold 2^32 pixels");
    assert!(
        matches!(
            error,
            EwError::SceneDeclined(crate::renderer::gpu_backend::GpuSceneDecline::Invalid(
                crate::renderer::frame_scene::SceneError::FrameSize
            ))
        ),
        "{error:?}"
    );

    let (mut sum, mut half_b): (Vec<Vec3>, Vec<Vec3>) = (Vec::new(), Vec::new());
    let live = LiveTiles::from_indices(65_536, 65_536, 16, Vec::new());
    let error = pollster::block_on(renderer.accumulate_live_with_tools(
        LivePassRequest {
            scene: &scene,
            tools: &[],
            live: &live,
            sample_offset: 0,
            spp: 1,
        },
        &mut sum,
        &mut half_b,
    ))
    .expect_err("empty buffers cannot hold 2^32 pixels");
    assert!(
        matches!(
            error,
            EwError::SceneDeclined(crate::renderer::gpu_backend::GpuSceneDecline::Invalid(
                crate::renderer::frame_scene::SceneError::FrameSize
            ))
        ),
        "{error:?}"
    );
}
