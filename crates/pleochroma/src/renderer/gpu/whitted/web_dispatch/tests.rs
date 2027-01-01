use super::{WEB_CHUNK_PIXELS, WebSlot};
use crate::{
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource},
    },
    renderer::{
        engine::RayOptions,
        env_map::EnvironmentMap,
        frame_scene::FrameScene,
        gpu::{
            test_support::require_gpu,
            whitted::{WhittedGpuError, WhittedGpuRenderer, WhittedGpuScene},
        },
        whitted::WhittedPrep,
    },
};
use glam::Vec3;
use std::{future::Future, task::Context};

/// An 8x8 diamond scene lit by a uniform environment, uploaded with `aa_taps` taps.
fn uploaded_scene(renderer: &WhittedGpuRenderer, rgb: [f32; 3], aa_taps: u8) -> WhittedGpuScene {
    let camera = Camera::new(0.0, 0.0, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::diamond();
    let map = EnvironmentMap::uniform(4, 2, rgb);
    let scene = FrameScene {
        camera: &camera,
        width: 8,
        height: 8,
        planes: &[],
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: EnvironmentSource::hdr(&map),
    };
    let prep = WhittedPrep::new(
        &scene,
        Fluorescence::none(),
        RayOptions {
            aa_taps,
            fire: false,
        },
    )
    .expect("prep");
    renderer.prepare(&scene, &[], &prep).expect("upload")
}

/// A Ray-Traced renderer on the test device, or `None` when no GPU is available.
fn renderer_or_skip() -> Option<WhittedGpuRenderer> {
    let context = require_gpu()?;
    Some(
        pollster::block_on(WhittedGpuRenderer::from_context_async(context))
            .expect("compile Ray-Traced"),
    )
}

/// The four 16-pixel chunks of the 8x8 scene, every tap of each.
fn chunk_ranges(taps: u32) -> [(u32, u32, u32, u32); 4] {
    [0, 16, 32, 48].map(|first| (first, 16, 0, taps))
}

/// The native path's frame of every chunk range, flattened to floats.
fn native_floats(renderer: &mut WhittedGpuRenderer, scene: &WhittedGpuScene) -> Vec<f32> {
    let mut floats = Vec::new();
    for (first, pixels, offset, spp) in chunk_ranges(scene.taps) {
        let chunk = renderer
            .trace_chunk(scene, first, pixels, offset, spp)
            .expect("native chunk");
        floats.extend(chunk.iter().flat_map(Vec3::to_array));
    }
    floats
}

const fn is_declined(result: &Result<Vec<Vec3>, WhittedGpuError>) -> bool {
    matches!(result, Err(WhittedGpuError::Declined(_)))
}

/// The browser slot builds its bind group once per uploaded scene, not once per chunk:
/// every further chunk of a bound scene reuses the buffers and the bind group, and a new scene
/// builds exactly one more.
#[test]
fn the_browser_slot_builds_one_bind_group_per_scene_not_per_chunk() {
    let Some(context) = require_gpu() else {
        return;
    };
    let renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let camera = Camera::new(0.0, 0.0, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::diamond();
    let upload = |rgb: [f32; 3]| {
        let map = EnvironmentMap::uniform(4, 2, rgb);
        let scene = FrameScene {
            camera: &camera,
            width: 8,
            height: 8,
            planes: &[],
            facet_finishes: &[],
            material: &material,
            max_bounces: 4,
            environment: EnvironmentSource::hdr(&map),
        };
        let prep = WhittedPrep::new(
            &scene,
            Fluorescence::none(),
            RayOptions {
                aa_taps: 1,
                fire: false,
            },
        )
        .expect("prep");
        renderer.prepare(&scene, &[], &prep).expect("upload")
    };
    let first = upload([0.8, 0.6, 0.2]);
    let second = upload([0.1, 0.2, 0.3]);

    let mut slot = WebSlot::new(&renderer.ctx.device);
    for chunk in 0..4_u32 {
        slot.bind(&renderer, &first);
        let mut params = first.params;
        params.range = [chunk * 16, 16, 0, 1];
        slot.submit(&renderer, &params, 16).expect("chunk submits");
    }
    assert_eq!(
        slot.binds, 1,
        "four chunks of one scene share one bind group"
    );
    slot.bind(&renderer, &second);
    slot.bind(&renderer, &second);
    assert_eq!(slot.binds, 2, "a new scene builds one more bind group");
}

/// The real browser entry (`trace_web_chunk_async`) keeps its slot between chunks and
/// binds once per uploaded scene.
#[test]
fn the_browser_chunk_path_reuses_its_slot_through_the_real_entry() {
    let Some(mut renderer) = renderer_or_skip() else {
        return;
    };
    let first = uploaded_scene(&renderer, [0.8, 0.6, 0.2], 1);
    let second = uploaded_scene(&renderer, [0.1, 0.2, 0.3], 1);
    for (chunk, (from, pixels, offset, spp)) in chunk_ranges(first.taps).into_iter().enumerate() {
        pollster::block_on(renderer.trace_web_chunk_async(&first, from, pixels, offset, spp))
            .expect("browser chunk");
        let slot = renderer.web_slot.as_ref();
        assert!(slot.is_some(), "the slot is kept after chunk {chunk}");
        assert_eq!(slot.map(|s| s.binds), Some(1), "chunk {chunk} rebinds");
    }
    pollster::block_on(renderer.trace_web_chunk_async(&second, 0, 16, 0, second.taps))
        .expect("browser chunk of the second scene");
    assert_eq!(
        renderer.web_slot.as_ref().map(|s| s.binds),
        Some(2),
        "a second uploaded scene binds once more"
    );
}

/// The browser chunk path renders the bits the native chunk path renders.
#[test]
fn the_browser_chunk_path_matches_the_native_chunk_path() {
    let Some(mut renderer) = renderer_or_skip() else {
        return;
    };
    let scene = uploaded_scene(&renderer, [0.8, 0.6, 0.2], 2);
    let native = native_floats(&mut renderer, &scene);
    let mut web = Vec::new();
    for (first, pixels, offset, spp) in chunk_ranges(scene.taps) {
        let chunk =
            pollster::block_on(renderer.trace_web_chunk_async(&scene, first, pixels, offset, spp))
                .expect("browser chunk");
        web.extend(chunk.iter().flat_map(Vec3::to_array));
    }
    assert_eq!(web.len(), native.len());
    let differing = web
        .iter()
        .zip(&native)
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .count();
    println!(
        "browser vs native chunk path: {differing} of {} floats differ",
        web.len()
    );
    assert_eq!(
        differing, 0,
        "the browser chunk path differs from the native one"
    );
}

/// A browser chunk dropped while its slot is taken leaves no half-mapped slot behind; the
/// next call builds a fresh one and returns the values of the native path.
#[test]
fn a_dropped_browser_chunk_leaves_no_half_mapped_slot() {
    let Some(mut renderer) = renderer_or_skip() else {
        return;
    };
    let scene = uploaded_scene(&renderer, [0.8, 0.6, 0.2], 2);
    let native = native_floats(&mut renderer, &scene);
    {
        let mut context = Context::from_waker(std::task::Waker::noop());
        let mut chunk =
            std::pin::pin!(renderer.trace_web_chunk_async(&scene, 0, 16, 0, scene.taps));
        assert!(
            chunk.as_mut().poll(&mut context).is_pending(),
            "the chunk is in flight after one poll"
        );
    }
    assert!(
        renderer.web_slot.is_none(),
        "a dropped chunk leaves no slot behind"
    );
    let mut web = Vec::new();
    for (first, pixels, offset, spp) in chunk_ranges(scene.taps) {
        let chunk =
            pollster::block_on(renderer.trace_web_chunk_async(&scene, first, pixels, offset, spp))
                .expect("a full call after the dropped one");
        web.extend(chunk.iter().flat_map(Vec3::to_array));
    }
    assert!(
        web.iter()
            .zip(&native)
            .all(|(a, b)| a.to_bits() == b.to_bits()),
        "the values after a dropped chunk differ from the native path"
    );
}

/// A validation error on the browser chunk path declines the chunk; the device
/// is not reported lost.
///
/// The scope covers the bind and the submit only: it is popped right after the submit, before
/// the awaited readback, so it cannot catch another chunk's error (the renderer is `&mut`, so
/// two chunk futures cannot be driven side by side here).
///
/// A destroyed buffer of the upload is a validation error at submit. The slot of the failed
/// chunk is dropped, and no error scope stays pushed: a validation scope of the test around the
/// next good chunk pops empty.
#[test]
fn a_validation_error_on_the_browser_chunk_path_is_a_decline_not_a_lost_device() {
    let Some(mut renderer) = renderer_or_skip() else {
        return;
    };
    let good = uploaded_scene(&renderer, [0.8, 0.6, 0.2], 1);
    let before = pollster::block_on(renderer.trace_web_chunk_async(&good, 0, 16, 0, 1))
        .expect("good chunk before the failure");
    renderer.web_slot = None;
    let broken = uploaded_scene(&renderer, [0.1, 0.2, 0.3], 1);
    broken.planes.destroy();
    let result = pollster::block_on(renderer.trace_web_chunk_async(&broken, 0, 16, 0, 1));
    assert!(
        matches!(&result, Err(WhittedGpuError::Declined(text)) if text.starts_with("Ray-Traced dispatch: ")),
        "{result:?}"
    );
    assert!(renderer.healthy().is_ok(), "the device is not lost");
    assert!(
        renderer.web_slot.is_none(),
        "the slot of the failed chunk is dropped"
    );
    let scope = renderer
        .ctx
        .device
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let fresh = uploaded_scene(&renderer, [0.8, 0.6, 0.2], 1);
    let after = pollster::block_on(renderer.trace_web_chunk_async(&fresh, 0, 16, 0, 1))
        .expect("good chunk after the failure");
    assert!(
        pollster::block_on(scope.pop()).is_none(),
        "no error scope was left pushed"
    );
    assert!(
        before
            .iter()
            .zip(&after)
            .all(|(a, b)| a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits)),
        "the chunk after the failure differs from the one before"
    );
}

/// Ranges outside the scene or the slot capacity are declined and leave the slot alone.
#[test]
fn the_browser_chunk_path_declines_ranges_outside_the_scene() {
    let Some(mut renderer) = renderer_or_skip() else {
        return;
    };
    let scene = uploaded_scene(&renderer, [0.8, 0.6, 0.2], 2);
    let bad = [
        (0, 0, 0, 1),
        (0, WEB_CHUNK_PIXELS + 1, 0, 1),
        (scene.pixels - 15, 16, 0, 1),
        (0, 16, 0, 0),
        (0, 16, scene.taps, 1),
        (0, 16, 1, scene.taps),
    ];
    for (first, pixels, offset, spp) in bad {
        let result =
            pollster::block_on(renderer.trace_web_chunk_async(&scene, first, pixels, offset, spp));
        assert!(
            is_declined(&result),
            "range {first}/{pixels}/{offset}/{spp} is declined"
        );
        assert!(
            renderer.web_slot.is_none(),
            "a declined range builds no slot"
        );
    }
    pollster::block_on(renderer.trace_web_chunk_async(&scene, 0, 16, 0, 1)).expect("good chunk");
    let binds = renderer.web_slot.as_ref().map(|s| s.binds);
    assert_eq!(binds, Some(1));
    for (first, pixels, offset, spp) in bad {
        let result =
            pollster::block_on(renderer.trace_web_chunk_async(&scene, first, pixels, offset, spp));
        assert!(is_declined(&result));
        assert_eq!(
            renderer.web_slot.as_ref().map(|s| s.binds),
            binds,
            "a declined range leaves the kept slot untouched"
        );
    }
}
