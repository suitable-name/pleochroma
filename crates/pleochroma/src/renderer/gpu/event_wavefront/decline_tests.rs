//! Native GPU tests of how the event wavefront renderer reports the failures its device
//! recorded: a validation or out-of-memory error declines the request and keeps the device, a
//! loss stays a loss.
//!
//! Skips cleanly if no GPU adapter is available, unless `PLEOCHROMA_REQUIRE_GPU=1` is set.

use glam::Vec3;

use super::{EventWavefrontRenderer, EwError, compare::compare_frames};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
    renderer::{
        frame_scene::FrameScene,
        gpu::{
            context::{DECLINED_PREFIX, OUT_OF_MEMORY_TAG},
            frame::GpuFrameRenderer,
            test_support::context_or_skip,
        },
    },
};

const SIDE: u32 = 16;
const PIXELS: usize = (SIDE * SIDE) as usize;

/// Records `text` as the device's first failure, as its uncaptured-error handler does.
fn record_failure(renderer: &EventWavefrontRenderer, text: &str) {
    renderer.context().record_test_failure(text.to_owned());
}

/// One Spinel pass of one sample over a 16 x 16 frame into `accum`.
fn spinel_pass(renderer: &mut EventWavefrontRenderer, accum: &mut [Vec3]) -> Result<(), EwError> {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in material");
    let scene = FrameScene {
        camera: &camera,
        width: SIDE,
        height: SIDE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 6,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    pollster::block_on(renderer.accumulate(&scene, 0, 1, accum))
}

/// The frame `spinel_pass` renders on `renderer`.
fn spinel_frame(renderer: &mut EventWavefrontRenderer) -> Vec<Vec3> {
    let mut accum = vec![Vec3::ZERO; PIXELS];
    spinel_pass(renderer, &mut accum).expect("the pass renders");
    accum
}

#[test]
fn an_oversized_nested_zone_leaves_the_direct_gpu_and_live_outputs_untouched() {
    use crate::{
        optics::{
            absorption::{AbsorptionBand, AbsorptionTensor},
            zoning::{Zone, ZoneAbsorption, ZoneFrame, ZoneShape, ZonedAbsorption},
        },
        renderer::{
            adaptive::LiveTiles,
            buffers::{GpuGemMaterial, GpuZoneDecline},
            gpu::frame::GpuFrameError,
            gpu_backend::GpuSceneDecline,
        },
    };

    let name = "an_oversized_nested_zone_leaves_the_direct_gpu_and_live_outputs_untouched";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let mut regular = GpuFrameRenderer::with_context(ctx.clone()).expect("regular renderer");
    let mut ew = EventWavefrontRenderer::new(ctx);
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let bands = |count| {
        AbsorptionTensor::isotropic(
            (0..count)
                .map(|i| AbsorptionBand::new(10.0_f32.mul_add(i as f32, 450.0), 20.0, 0.1))
                .collect(),
        )
    };
    let material = GemMaterial::diamond().with_zoning(ZonedAbsorption {
        frame: ZoneFrame::IDENTITY,
        base: ZoneAbsorption::per_mm(bands(1)),
        zones: vec![Zone {
            shape: ZoneShape::HalfSpace {
                normal: glam::DVec3::X,
                offset: 0.0,
            },
            absorption: ZoneAbsorption::per_mm(bands(8)),
        }],
        boundary_softness_mm: 0.0,
        follows_axis: false,
    });
    let config = FrameScene {
        camera: &camera,
        width: 8,
        height: 8,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let mut sum = [Vec3::ONE; 64];
    pollster::block_on(ew.accumulate(&config, 0, 1, &mut sum)).expect("exact capacity renders");
    assert!(sum.iter().any(|pixel| *pixel != Vec3::ONE));
    let mut bad = material.clone();
    bad.zoning.as_mut().expect("zoning").zones[0].absorption = ZoneAbsorption::per_mm(bands(9));
    let config = FrameScene {
        material: &bad,
        ..config
    };
    let reason = GpuSceneDecline::Zone(GpuZoneDecline::TooManyBands);
    assert!(matches!(
        GpuGemMaterial::try_encode(&bad),
        Err(GpuZoneDecline::TooManyBands)
    ));
    let mut direct = [Vec3::ONE; 64];
    let mut live_sum = [Vec3::ONE; 64];
    let mut half = [Vec3::splat(2.0); 64];
    assert!(matches!(
        regular.accumulate(&config, 0, 1, &mut direct),
        Err(GpuFrameError::SceneDeclined(got)) if got == reason,
    ));
    assert!(matches!(
        pollster::block_on(ew.accumulate(&config, 0, 1, &mut direct)),
        Err(EwError::SceneDeclined(got)) if got == reason,
    ));
    let tiles = LiveTiles::all(8, 8, 8);
    let request = super::LivePassRequest {
        scene: &config,
        tools: &[],
        live: &tiles,
        sample_offset: 0,
        spp: 1,
    };
    assert!(matches!(
        pollster::block_on(ew.accumulate_live_with_tools(request, &mut live_sum, &mut half)),
        Err(EwError::SceneDeclined(got)) if got == reason,
    ));
    assert_eq!(direct, [Vec3::ONE; 64]);
    assert_eq!(live_sum, [Vec3::ONE; 64]);
    assert_eq!(half, [Vec3::splat(2.0); 64]);
}

/// A validation error or an out-of-memory error the device recorded is a
/// decline, never a lost device: the check reports `Declined` once and forgets the mark, the
/// same renderer renders the same frame afterwards, a pass over a recorded failure leaves the
/// caller's buffer as it was, and a megakernel frame on the same context is not blocked by a
/// mark left behind.
#[test]
fn ew_a_recoverable_device_error_is_a_decline_and_the_device_stays_usable() {
    let name = "ew_a_recoverable_device_error_is_a_decline_and_the_device_stays_usable";
    let (Some(ctx), Some(fresh_ctx)) = (context_or_skip(name), context_or_skip(name)) else {
        return;
    };
    let mut renderer = EventWavefrontRenderer::new(ctx);
    let want = spinel_frame(&mut EventWavefrontRenderer::new(fresh_ctx));
    assert!(renderer.check_uncaptured_error().is_ok());

    let validation = format!("{DECLINED_PREFIX}Validation Error: bind group");
    let out_of_memory = format!("{DECLINED_PREFIX}{OUT_OF_MEMORY_TAG}Out of memory");
    for text in [&validation, &out_of_memory] {
        record_failure(&renderer, text);
        let error = renderer
            .check_uncaptured_error()
            .expect_err("a recorded failure must not pass silently");
        let reason = text
            .strip_prefix(DECLINED_PREFIX)
            .expect("the recorded text carries the decline prefix");
        assert!(
            matches!(&error, EwError::Declined(detail) if detail == reason),
            "{text}: {error:?}"
        );
        assert!(!error.is_device_failure(), "{text}: {error:?}");
        assert_eq!(renderer.context().failure(), None, "{text}");
        assert!(renderer.check_uncaptured_error().is_ok(), "{text}");
        let got = spinel_frame(&mut renderer);
        let diff = compare_frames(&want, &got, 1);
        assert_eq!(diff.differing_pixels, 0, "{text}: {diff:?}");

        record_failure(&renderer, text);
        let mut accum = vec![Vec3::ZERO; PIXELS];
        let error = spinel_pass(&mut renderer, &mut accum).expect_err("the pass is declined");
        assert!(matches!(error, EwError::Declined(_)), "{text}: {error:?}");
        assert_eq!(
            accum,
            vec![Vec3::ZERO; PIXELS],
            "{text}: a declined pass wrote"
        );
        let got = spinel_frame(&mut renderer);
        let diff = compare_frames(&want, &got, 1);
        assert_eq!(diff.differing_pixels, 0, "{text}: {diff:?}");
    }

    record_failure(&renderer, &validation);
    assert!(matches!(
        renderer.check_uncaptured_error(),
        Err(EwError::Declined(_))
    ));
    let mut megakernel = GpuFrameRenderer::with_context(renderer.context().clone())
        .expect("the megakernel renderer takes the same context");
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in material");
    let scene = FrameScene {
        camera: &camera,
        width: SIDE,
        height: SIDE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 6,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let mut accum = vec![Vec3::ZERO; PIXELS];
    megakernel
        .accumulate(&scene, 0, 1, &mut accum)
        .expect("a megakernel frame right after the decline renders");
}

/// A validation failure the device records while a kernel builds names that kernel
/// (`KernelCompile` with the reason) and is forgotten, so the next call on the same renderer
/// renders instead of declining on a stale mark.
#[test]
fn ew_a_declined_failure_during_a_kernel_build_does_not_outlive_its_call() {
    let name = "ew_a_declined_failure_during_a_kernel_build_does_not_outlive_its_call";
    let (Some(ctx), Some(fresh_ctx)) = (context_or_skip(name), context_or_skip(name)) else {
        return;
    };
    let mut renderer = EventWavefrontRenderer::new(ctx);
    let want = spinel_frame(&mut EventWavefrontRenderer::new(fresh_ctx));
    renderer.test_build_failure = Some(format!("{DECLINED_PREFIX}Validation Error: shader"));
    let mut accum = vec![Vec3::ZERO; PIXELS];
    let error = spinel_pass(&mut renderer, &mut accum).expect_err("the build is reported");
    assert!(
        matches!(&error, EwError::KernelCompile { detail, .. } if detail == "Validation Error: shader"),
        "{error:?}"
    );
    assert_eq!(accum, vec![Vec3::ZERO; PIXELS], "the failed call wrote");
    assert!(!error.is_device_failure());
    assert_eq!(renderer.context().failure(), None);
    assert!(renderer.check_uncaptured_error().is_ok());
    let got = spinel_frame(&mut renderer);
    let diff = compare_frames(&want, &got, 1);
    assert_eq!(diff.differing_pixels, 0, "{diff:?}");
}

/// A loss the device records while a kernel builds is a lost device, not a kernel the
/// device refused: `DeviceLost`, a device failure, and the mark stays.
#[test]
fn ew_a_device_lost_during_a_kernel_build_is_device_lost() {
    let name = "ew_a_device_lost_during_a_kernel_build_is_device_lost";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let mut renderer = EventWavefrontRenderer::new(ctx);
    renderer.test_build_failure = Some("device lost (Unknown): build".to_owned());
    let mut accum = vec![Vec3::ZERO; PIXELS];
    let error = spinel_pass(&mut renderer, &mut accum).expect_err("the build is reported");
    assert!(
        matches!(&error, EwError::DeviceLost(text) if text.contains("build")),
        "{error:?}"
    );
    assert!(error.is_device_failure());
    assert_eq!(accum, vec![Vec3::ZERO; PIXELS], "the failed call wrote");
    assert!(matches!(
        renderer.check_uncaptured_error(),
        Err(EwError::DeviceLost(_))
    ));
}

/// A device that is truly lost stays a loss: `DeviceLost`, a device failure, and the
/// mark is kept (it is never cleared as a decline).
#[test]
fn ew_a_lost_device_is_still_device_lost() {
    let name = "ew_a_lost_device_is_still_device_lost";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let renderer = EventWavefrontRenderer::new(ctx);
    record_failure(&renderer, "device lost (Unknown): test");
    for _ in 0..2 {
        let error = renderer
            .check_uncaptured_error()
            .expect_err("a lost device is reported every time");
        assert!(matches!(error, EwError::DeviceLost(_)), "{error:?}");
        assert!(error.is_device_failure());
    }
    assert_eq!(
        renderer.context().failure().as_deref(),
        Some("device lost (Unknown): test")
    );
}
