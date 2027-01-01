//! A render Worker's optical diagnostics jobs: the analytical pass tiles on the cached scene
//! and the pattern-stack job's refusals and cancellation.

use super::{
    tests::{init, spec, ticking_clock},
    *,
};
use pleochroma::{
    color::metrics::{OpticalImage, OpticalImageRequest, OpticalPixel, evaluate_optical_image},
    geometry::tool::StoneGeometry,
    optics::raytracer::{Camera, DEFAULT_FOV_DEG},
    renderer::engine::{EngineSpec, RayOptions, RenderEngine},
};
use pleochroma_editor::optical_view::{passes::tile_rows, patterns::NOTE_FAILED};

fn tile(serial: u64, projection: [u32; 2], band: (u32, u32), samples: u32) -> ToWorker {
    ToWorker::OpticalTile {
        serial,
        camera: [0.6, 0.35, 4.2, 0.0, 0.0, 0.0],
        projection,
        tile: [0, band.0, projection[0], band.1],
        samples,
        want_fire: true,
        want_scintillation: false,
    }
}

fn image_of(reply: Option<FromWorker>) -> (u64, OpticalImage) {
    match reply {
        Some(FromWorker::OpticalTile { serial, image }) => (serial, OpticalImage::from(image)),
        other => panic!("expected an optical tile, got {other:?}"),
    }
}

/// An optical tile of the Worker's cached scene carries the pixels a direct pass on the built
/// scene gives for those rows, and the tile's origin places them in the frame.
#[test]
fn an_optical_tile_evaluates_the_cached_scene_like_the_direct_pass() {
    let mut handler = init(WorkerRole::Render);
    let clock = ticking_clock();
    let scene_spec = spec(None);
    assert_eq!(
        handler.handle(
            ToWorker::SetScene {
                scene_id: 1,
                spec: scene_spec.clone(),
            },
            &clock,
        ),
        None
    );
    let projection = [scene_spec.width, scene_spec.height];
    let bands = tile_rows(projection[1], 2);
    assert_eq!(bands.len(), 2, "two bands of the 6 x 4 frame");
    let scene = OwnedScene::build(&scene_spec, None).expect("the scene builds");
    let camera = Camera::new(0.6, 0.35, 4.2, DEFAULT_FOV_DEG).expect("a fixed pose is a camera");
    let full = evaluate_optical_image(
        &OpticalImageRequest {
            camera: &camera,
            width: projection[0],
            height: projection[1],
            samples: 1,
            projection_size: None,
            tile_origin: None,
            geometry: StoneGeometry {
                planes: scene.planes(),
                tools: scene.tools(),
            },
            finishes: scene.finishes(),
            material: scene.material(),
            environment: scene.optical_environment(0.6),
            want_fire: true,
            want_scintillation: false,
            pose: Some([0.6, 0.35, 4.2]),
        },
        || false,
    )
    .expect("the direct pass evaluates");
    assert!(full.total.hits > 0, "the frame meets the stone");
    let mut merged = vec![OpticalPixel::default(); full.pixels.len()];
    for &(y0, rows) in &bands {
        let (serial, image) = image_of(handler.handle(tile(7, projection, (y0, rows), 1), &clock));
        assert_eq!(serial, 7);
        assert_eq!(image.width, projection[0]);
        assert_eq!(image.height, rows);
        assert_eq!(image.origin, [0, y0], "the tile is placed at its row");
        assert_eq!(image.samples, 1);
        assert!(image.fire_computed);
        assert!(!image.scint_computed);
        let start = (y0 * projection[0]) as usize;
        merged[start..start + image.pixels.len()].copy_from_slice(&image.pixels);
    }
    for (index, (sampled, direct)) in merged.iter().zip(&full.pixels).enumerate() {
        assert_eq!(sampled.hits, direct.hits, "pixel {index} hits");
        assert_eq!(sampled.classes, direct.classes, "pixel {index} classes");
        assert_eq!(
            sampled.fire_sum_deg.to_bits(),
            direct.fire_sum_deg.to_bits(),
            "pixel {index} fire"
        );
    }
}

/// A tile whose serial was cancelled fails without tracing; a newer serial runs.
#[test]
fn a_cancelled_optical_tile_fails_and_a_newer_serial_runs() {
    let mut handler = init(WorkerRole::Render);
    let clock = ticking_clock();
    assert_eq!(
        handler.handle(
            ToWorker::SetScene {
                scene_id: 1,
                spec: spec(None)
            },
            &clock
        ),
        None
    );
    assert_eq!(handler.handle(ToWorker::Cancel { job_id: 5 }, &clock), None);
    let Some(FromWorker::OpticalFailed { serial, error }) =
        handler.handle(tile(5, [6, 4], (0, 4), 1), &clock)
    else {
        panic!("a cancelled tile fails");
    };
    assert_eq!(serial, 5);
    assert_eq!(error, "cancelled");
    let (serial, image) = image_of(handler.handle(tile(6, [6, 4], (0, 4), 1), &clock));
    assert_eq!(serial, 6);
    assert_eq!((image.width, image.height), (6, 4));
}

/// A tile without a scene, in the Ray-Traced view, or with a camera that makes no camera
/// fails with a message that says why.
#[test]
fn an_optical_tile_needs_a_scene_the_path_traced_view_and_a_camera() {
    let mut handler = init(WorkerRole::Render);
    let clock = ticking_clock();
    let Some(FromWorker::OpticalFailed { serial, error }) =
        handler.handle(tile(1, [6, 4], (0, 4), 1), &clock)
    else {
        panic!("no scene fails");
    };
    assert_eq!(serial, 1);
    assert!(error.contains("no scene"), "{error}");
    assert_eq!(
        handler.handle(
            ToWorker::SetScene {
                scene_id: 1,
                spec: spec(None)
            },
            &clock
        ),
        None
    );
    assert_eq!(
        handler.handle(
            ToWorker::SetEngine {
                scene_id: 1,
                engine: EngineSpec {
                    engine: RenderEngine::RayTraced,
                    ray: RayOptions {
                        aa_taps: 8,
                        fire: false,
                    },
                },
            },
            &clock
        ),
        None
    );
    let Some(FromWorker::OpticalFailed { serial, error }) =
        handler.handle(tile(2, [6, 4], (0, 4), 1), &clock)
    else {
        panic!("the Ray-Traced view has no analytical pass");
    };
    assert_eq!(serial, 2);
    assert!(error.contains("Path-Traced"), "{error}");
    assert_eq!(
        handler.handle(
            ToWorker::SetEngine {
                scene_id: 1,
                engine: EngineSpec::default(),
            },
            &clock
        ),
        None
    );
    let mut broken = tile(3, [6, 4], (0, 4), 1);
    if let ToWorker::OpticalTile { camera, .. } = &mut broken {
        camera[2] = f32::NAN;
    }
    let Some(FromWorker::OpticalFailed { serial, error }) = handler.handle(broken, &clock) else {
        panic!("a broken camera fails");
    };
    assert_eq!(serial, 3);
    assert!(error.contains("camera"), "{error}");
}

/// A scene the Worker takes can still close no solid (one plane): its stone has no extent, and
/// the pattern-stack job says that the design could not be looked at. Fails when such a stone
/// is answered with layers or with another sentence.
#[test]
fn the_pattern_stack_job_of_a_stone_without_an_extent_says_it_could_not_look() {
    let mut handler = init(WorkerRole::Render);
    let clock = ticking_clock();
    let mut open = spec(None);
    open.planes.truncate(1);
    assert_eq!(
        handler.handle(
            ToWorker::SetScene {
                scene_id: 1,
                spec: open
            },
            &clock
        ),
        None,
        "the scene is taken"
    );
    let Some(FromWorker::OpticalFailed { serial, error }) =
        handler.handle(ToWorker::PatternStack { serial: 4 }, &clock)
    else {
        panic!("a stone without an extent has no layers");
    };
    assert_eq!(serial, 4);
    assert_eq!(error, NOTE_FAILED);
}

/// The pattern-stack job fails without a scene, in the Ray-Traced view and with "cancelled"
/// after its serial is cancelled; only render Workers take either optical message.
#[test]
fn the_pattern_stack_job_fails_without_a_scene_in_the_path_traced_view_or_when_cancelled() {
    let mut handler = init(WorkerRole::Render);
    let clock = ticking_clock();
    let Some(FromWorker::OpticalFailed { serial, error }) =
        handler.handle(ToWorker::PatternStack { serial: 1 }, &clock)
    else {
        panic!("no scene fails");
    };
    assert_eq!(serial, 1);
    assert!(error.contains("no scene"), "{error}");
    assert_eq!(
        handler.handle(
            ToWorker::SetScene {
                scene_id: 1,
                spec: spec(None)
            },
            &clock
        ),
        None
    );
    assert_eq!(
        handler.handle(
            ToWorker::SetEngine {
                scene_id: 1,
                engine: EngineSpec {
                    engine: RenderEngine::RayTraced,
                    ray: RayOptions {
                        aa_taps: 8,
                        fire: false,
                    },
                },
            },
            &clock
        ),
        None
    );
    let Some(FromWorker::OpticalFailed { serial, error }) =
        handler.handle(ToWorker::PatternStack { serial: 3 }, &clock)
    else {
        panic!("the Ray-Traced view has no rock layers");
    };
    assert_eq!(serial, 3);
    assert!(error.contains("Path-Traced"), "{error}");
    assert_eq!(
        handler.handle(
            ToWorker::SetEngine {
                scene_id: 1,
                engine: EngineSpec::default(),
            },
            &clock
        ),
        None
    );
    assert_eq!(handler.handle(ToWorker::Cancel { job_id: 9 }, &clock), None);
    let Some(FromWorker::OpticalFailed { serial, error }) =
        handler.handle(ToWorker::PatternStack { serial: 9 }, &clock)
    else {
        panic!("a cancelled trace fails");
    };
    assert_eq!(serial, 9);
    assert_eq!(error, "cancelled");
    let mut solver = init(WorkerRole::Solve);
    assert!(matches!(
        solver.handle(ToWorker::PatternStack { serial: 2 }, &clock),
        Some(FromWorker::Error { .. })
    ));
    assert!(matches!(
        solver.handle(tile(2, [6, 4], (0, 4), 1), &clock),
        Some(FromWorker::Error { .. })
    ));
}
