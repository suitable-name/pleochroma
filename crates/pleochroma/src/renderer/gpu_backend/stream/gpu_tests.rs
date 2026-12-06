//! Stream tests that need an adapter.
//!
//! They skip with a printed note on a machine with no adapter, and fail instead when
//! `PLEOCHROMA_REQUIRE_GPU=1` (see the parent module's `acquire_or_skip`). Every result is
//! compared bit for bit with the same picture traced alone through
//! [`GpuBackend::try_accumulate_cancellable`].

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use bytemuck::Zeroable;
use glam::Vec3;

use super::{GpuStream, StreamConfig, StreamItem, StreamOutcome};
use crate::{
    geometry::{
        GpuFacetPlane,
        cuts::StandardGemCuts,
        tool::{GPU_MAX_TOOL_PRIMITIVES, ToolPrimitive},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, environment::TrayShadowMap, surface::SurfaceScene},
    },
    renderer::{
        gpu::{
            environment_check::build_tray_shadow_check_map,
            frame::{DECLINE_INVALID, DECLINE_TOO_MANY_TOOLS, DeclineReason, PreparedPicture},
        },
        gpu_backend::{
            GpuAccumulate, GpuBackend, GpuSceneRef,
            tests::{acquire_or_skip, bits},
        },
    },
};

/// One test picture, owning what its scene borrows.
struct Spec {
    camera: Camera,
    material: GemMaterial,
    width: u32,
    height: u32,
    first_sample: u32,
    samples: u32,
    /// `Some` for a stone on a tray with a shadow.
    shadow: Option<TrayShadowMap>,
}

impl Spec {
    fn new(
        material: GemMaterial,
        yaw: f32,
        (width, height): (u32, u32),
        first_sample: u32,
        samples: u32,
    ) -> Self {
        Self {
            camera: Camera::new(yaw, 0.28, 5.0, 18.0),
            material,
            width,
            height,
            first_sample,
            samples,
            shadow: None,
        }
    }

    /// The same picture under the light tent with a tray shadow.
    fn with_tray(mut self) -> Self {
        self.shadow = Some(build_tray_shadow_check_map());
        self
    }

    fn scene<'a>(&'a self, planes: &'a [GpuFacetPlane]) -> GpuSceneRef<'a> {
        let environment = self.shadow.as_ref().map_or_else(
            || LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
            |map| {
                LightingPreset::LightTent
                    .studio(1.0, 0.0, 0.5)
                    .with_backdrop(0.23)
                    .with_tray_shadow(Some(map))
            },
        );
        GpuSceneRef {
            camera: &self.camera,
            width: self.width,
            height: self.height,
            planes,
            facet_finishes: &[],
            material: &self.material,
            max_bounces: 2,
            environment,
            estimator: None,
        }
    }

    const fn pixels(&self) -> usize {
        self.width as usize * self.height as usize
    }
}

fn material(name: &str) -> GemMaterial {
    GemMaterial::by_name(name).expect("built-in")
}

/// The picture traced alone: what the stream must reproduce.
fn alone(backend: &GpuBackend, spec: &Spec, planes: &[GpuFacetPlane]) -> Vec<Vec3> {
    let mut accum = vec![Vec3::ZERO; spec.pixels()];
    let outcome = backend.try_accumulate_cancellable(
        &spec.scene(planes),
        spec.first_sample,
        spec.samples,
        &mut accum,
        &AtomicBool::new(false),
    );
    assert_eq!(
        outcome,
        GpuAccumulate::Done,
        "the reference render must succeed"
    );
    accum
}

fn stream_item(id: u64, spec: &Spec, planes: &[GpuFacetPlane]) -> StreamItem {
    let picture = PreparedPicture::build(&spec.scene(planes), &[], SurfaceScene::IDEAL)
        .expect("the scene prepares");
    StreamItem::new(id, picture, spec.first_sample, spec.samples)
}

fn collect(stream: &GpuStream, count: usize) -> Vec<StreamOutcome> {
    (0..count)
        .map(|_| {
            stream
                .outcomes()
                .recv_timeout(Duration::from_secs(120))
                .expect("an outcome arrives")
        })
        .collect()
}

fn id_of(index: usize) -> u64 {
    u64::try_from(index).expect("a small index")
}

/// Asserts that `outcome` is `Done` for picture `index` with exactly `expected` as its sum.
fn assert_done_equals(outcome: &StreamOutcome, index: usize, expected: &[Vec3]) {
    let StreamOutcome::Done { id, accum } = outcome else {
        panic!("picture {index} was not traced: {outcome:?}");
    };
    assert_eq!(*id, id_of(index), "outcomes keep the submission order");
    assert_eq!(
        bits(accum),
        bits(expected),
        "picture {index} differs from its single-picture render"
    );
}

/// Six pictures: three material classes, two sizes, studio and tray.
fn six_pictures() -> Vec<Spec> {
    let (large, small) = ((64, 48), (40, 40));
    vec![
        Spec::new(GemMaterial::diamond(), 0.35, large, 0, 3),
        Spec::new(material("Ruby"), 0.9, small, 5, 2),
        Spec::new(material("Tanzanite"), 1.7, large, 0, 4),
        Spec::new(GemMaterial::diamond(), 0.5, small, 2, 2).with_tray(),
        Spec::new(material("Ruby"), 1.1, large, 0, 3).with_tray(),
        Spec::new(material("Tanzanite"), 2.2, small, 1, 2).with_tray(),
    ]
}

/// The stream equals the single-picture path bit for bit at every ring depth.
#[test]
fn stream_matches_single_picture_bits() {
    let Some(backend) = acquire_or_skip("stream_matches_single_picture_bits") else {
        return;
    };
    let backend = Arc::new(backend);
    let planes = StandardGemCuts::standard_round_brilliant();
    let specs = six_pictures();
    let expected: Vec<Vec<Vec3>> = specs
        .iter()
        .map(|spec| alone(&backend, spec, &planes))
        .collect();
    for ring in 2..=4 {
        let stream = backend
            .open_stream(StreamConfig {
                ring: Some(ring),
                ..StreamConfig::default()
            })
            .expect("a stream opens");
        for (index, spec) in specs.iter().enumerate() {
            stream
                .submit(stream_item(id_of(index), spec, &planes))
                .expect("the stream is open");
        }
        for (index, outcome) in collect(&stream, specs.len()).iter().enumerate() {
            assert_done_equals(outcome, index, &expected[index]);
            if let StreamOutcome::Done { accum, .. } = outcome {
                assert!(
                    accum.iter().any(|pixel| pixel.length_squared() > 0.0),
                    "ring {ring}: picture {index} must carry radiance"
                );
            }
        }
        let stats = stream.close();
        assert_eq!(stats.pictures, 6, "ring {ring}");
    }
}

/// Pictures the GPU declines are reported in place and their neighbours are traced.
///
/// A picture over the tool limit never reaches the stream: preparing it fails with its decline
/// reason. One the renderer declines at bind time (more samples per pixel than one dispatch
/// holds) is reported as `Declined` in the middle of the stream.
#[test]
fn stream_mixed_classes_and_declines() {
    let Some(backend) = acquire_or_skip("stream_mixed_classes_and_declines") else {
        return;
    };
    let backend = Arc::new(backend);
    let planes = StandardGemCuts::standard_round_brilliant();

    let over_tools = vec![ToolPrimitive::zeroed(); GPU_MAX_TOOL_PRIMITIVES + 1];
    let probe = Spec::new(GemMaterial::diamond(), 0.3, (8, 8), 0, 1);
    let refused = PreparedPicture::build(&probe.scene(&planes), &over_tools, SurfaceScene::IDEAL);
    assert_eq!(
        refused.err(),
        Some(DeclineReason(DECLINE_TOO_MANY_TOOLS)),
        "a picture over the tool limit declines when it is prepared"
    );

    let traced = [
        Spec::new(GemMaterial::diamond(), 0.35, (64, 48), 0, 3),
        Spec::new(material("Ruby"), 0.9, (40, 40), 0, 2),
        Spec::new(material("Tanzanite"), 1.7, (64, 48), 0, 4),
        Spec::new(GemMaterial::diamond(), 2.0, (40, 40), 3, 2),
    ];
    let expected: Vec<Vec<Vec3>> = traced
        .iter()
        .map(|spec| alone(&backend, spec, &planes))
        .collect();
    let too_deep = Spec::new(GemMaterial::diamond(), 0.4, (16, 16), 0, 5_000_000);

    let stream = backend
        .open_stream(StreamConfig::default())
        .expect("a stream opens");
    let order = [Some(0), Some(1), None, Some(2), Some(3)];
    for (index, which) in order.iter().enumerate() {
        let spec = which.map_or(&too_deep, |picture| &traced[picture]);
        stream
            .submit(stream_item(id_of(index), spec, &planes))
            .expect("the stream is open");
    }
    for (index, outcome) in collect(&stream, order.len()).iter().enumerate() {
        match order[index] {
            Some(picture) => assert_done_equals(outcome, index, &expected[picture]),
            None => assert!(
                matches!(
                    outcome,
                    StreamOutcome::Declined { id, reason }
                        if *id == id_of(index) && *reason == DECLINE_INVALID
                ),
                "the over-deep picture must be declined in place, got {outcome:?}"
            ),
        }
    }
}

/// A cancel flag ends a picture between chunks without a "still mapped" panic, and the stream
/// traces the next picture correctly afterwards.
#[test]
fn stream_cancel_mid_picture() {
    let Some(backend) = acquire_or_skip("stream_cancel_mid_picture") else {
        return;
    };
    let backend = Arc::new(backend);
    let planes = StandardGemCuts::standard_round_brilliant();
    // 12.6 million (pixel, sample) tuples: the first, uncalibrated chunks are capped at one
    // million, so the picture takes a dozen chunks and the flag can fire between two of them.
    let big = Spec::new(GemMaterial::diamond(), 0.35, (1024, 768), 0, 16);
    let next = Spec::new(material("Ruby"), 0.9, (64, 48), 0, 3);
    let expected = alone(&backend, &next, &planes);

    let stream = backend
        .open_stream(StreamConfig::default())
        .expect("a stream opens");
    let cancel = Arc::new(AtomicBool::new(false));
    stream
        .submit(stream_item(0, &big, &planes).with_cancel(Arc::clone(&cancel)))
        .expect("open");
    stream.submit(stream_item(1, &next, &planes)).expect("open");
    let deadline = Instant::now() + Duration::from_secs(60);
    while stream.stats().chunks == 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(1));
    }
    cancel.store(true, Ordering::SeqCst);
    let outcomes = collect(&stream, 2);
    // A fast adapter may have finished the picture before the flag was seen.
    assert!(
        matches!(
            outcomes[0],
            StreamOutcome::Cancelled { id: 0 } | StreamOutcome::Done { id: 0, .. }
        ),
        "the first picture is cancelled or already done, got {:?}",
        outcomes[0]
    );
    assert_done_equals(&outcomes[1], 1, &expected);

    // The stream stays usable: the same picture again.
    stream.submit(stream_item(2, &next, &planes)).expect("open");
    let again = collect(&stream, 1);
    assert_done_equals(&again[0], 2, &expected);
}

/// A single-picture request on the same backend completes while a stream runs, and neither side
/// changes its result (the feeder hands the turn over after `CHUNKS_PER_TURN` chunks).
#[test]
fn stream_yields_to_foreign_caller() {
    let Some(backend) = acquire_or_skip("stream_yields_to_foreign_caller") else {
        return;
    };
    let backend = Arc::new(backend);
    let planes = StandardGemCuts::standard_round_brilliant();
    // Large enough that every picture needs more than `CHUNKS_PER_TURN` chunks.
    let specs = [
        Spec::new(material("Spinel"), 0.2, (512, 384), 0, 4),
        Spec::new(material("Ruby"), 1.1, (400, 300), 3, 4),
        Spec::new(GemMaterial::diamond(), 2.0, (320, 320), 0, 4),
    ];
    let foreign = Spec::new(material("Spinel"), 0.7, (384, 256), 2, 4);
    let expected: Vec<Vec<Vec3>> = specs
        .iter()
        .map(|spec| alone(&backend, spec, &planes))
        .collect();
    let expected_foreign = alone(&backend, &foreign, &planes);

    let stream = backend
        .open_stream(StreamConfig::default())
        .expect("a stream opens");
    for (index, spec) in specs.iter().enumerate() {
        stream
            .submit(stream_item(id_of(index), spec, &planes))
            .expect("open");
    }
    for _ in 0..3 {
        let mut accum = vec![Vec3::ZERO; foreign.pixels()];
        let outcome = backend.try_accumulate_cancellable(
            &foreign.scene(&planes),
            foreign.first_sample,
            foreign.samples,
            &mut accum,
            &AtomicBool::new(false),
        );
        assert_eq!(
            outcome,
            GpuAccumulate::Done,
            "the foreign request completes"
        );
        assert_eq!(
            bits(&accum),
            bits(&expected_foreign),
            "the foreign request changed during the stream"
        );
    }
    for (index, outcome) in collect(&stream, specs.len()).iter().enumerate() {
        assert_done_equals(outcome, index, &expected[index]);
    }
}

/// Pictures of 160 x 160, then one of 320 x 320, then 160 x 160 again with the ring at three and
/// no size hint: the ring grows in the middle of the stream, and every picture still equals its
/// single-picture result (the barrier read no slot that was being replaced).
#[test]
fn stream_growing_picture_mid_stream() {
    let Some(backend) = acquire_or_skip("stream_growing_picture_mid_stream") else {
        return;
    };
    let backend = Arc::new(backend);
    let planes = StandardGemCuts::standard_round_brilliant();
    let sizes = [160, 160, 160, 320, 160, 160, 160];
    let specs: Vec<Spec> = sizes
        .iter()
        .enumerate()
        .map(|(index, &size)| {
            Spec::new(
                GemMaterial::diamond(),
                0.2_f32.mul_add(f32::from(u8::try_from(index).expect("few pictures")), 0.3),
                (size, size),
                0,
                3,
            )
        })
        .collect();
    let expected: Vec<Vec<Vec3>> = specs
        .iter()
        .map(|spec| alone(&backend, spec, &planes))
        .collect();

    let stream = backend
        .open_stream(StreamConfig {
            ring: Some(3),
            ..StreamConfig::default()
        })
        .expect("a stream opens");
    for (index, spec) in specs.iter().enumerate() {
        stream
            .submit(stream_item(id_of(index), spec, &planes))
            .expect("open");
    }
    for (index, outcome) in collect(&stream, specs.len()).iter().enumerate() {
        assert_done_equals(outcome, index, &expected[index]);
    }
    let stats = stream.close();
    println!("stream_growing_picture_mid_stream: {stats:?}");
    assert!(
        stats.ring_barriers <= 1,
        "only the 320 x 320 picture can make the ring grow with chunks queued"
    );
}
